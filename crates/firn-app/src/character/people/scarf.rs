//! Scarves. A wrap lies in two turns over the collar; tails, a cowl or the point
//! of a bandana hang from it. The long tails stream from the scarf bones. A bandana ends
//! in a short knot, and only its front moves.

use super::body::{Form, Hold};
use super::coat::{self, Coat};
use super::field::{blend, bump, limb, mix, noise, step};
use super::material::{Material, Slot, Weave};
use super::net::{Skin, lines};
use super::sew::{Corner, Piece};
use super::{Detail, Kind, Style, Wearer};
use crate::character::look::{Look, Part, Pattern};
use crate::character::skeleton::Bone;
use glam::{Vec2, Vec3};
use std::f32::consts::TAU;

const LONG: u8 = 1;
const LOOP: u8 = 2;
const BANDANA: u8 = 3;

pub const KIND: Kind = Kind {
    styles: &[
        Style {
            name: "None",
            like: 0,
        },
        Style {
            name: "Long",
            like: LONG,
        },
        Style {
            name: "Loop",
            like: LOOP,
        },
        Style {
            name: "Bandana",
            like: BANDANA,
        },
    ],
    // The coat it lies on.
    pieces: &[(&[Part::Scarf, Part::Jacket, Part::Pack, Part::Gloves], make)],
    paint,
};

fn paint(look: &Look, _: &Form) -> Vec<(Slot, Material)> {
    let choice = look.part(Part::Scarf);
    // The snowflakes are knitted into the bandana. The other designs
    // are printed on the thin shell.
    let weave = if choice.style == BANDANA && choice.pattern != Pattern::Flakes {
        Weave::Shell
    } else {
        Weave::Knit
    };
    let cloth = Material::of(choice, weave).cloth().folds(0.0022);
    vec![(Slot::Scarf, cloth)]
}

/// Places round the neck where the collar is measured.
const ROUND: usize = 48;
const NECK: Vec3 = Vec3::new(0., 1.585, -0.012);

struct Wrap {
    /// How far out the collar goes, from the front to the left.
    collar: [f32; ROUND],
    full: f32,
    /// How far it hangs down in front.
    low: f32,
    /// One thin cloth and not two thick turns, between which the collar would show.
    thin: bool,
}

impl Wrap {
    fn new(coat: &Coat, full: f32, low: f32, thin: bool) -> Self {
        let collar = std::array::from_fn(|i| {
            let (s, c) = (i as f32 / ROUND as f32 * TAU).sin_cos();
            // From the outside in.
            let mut r = 0.20;
            for _ in 0..16 {
                r -= 0.8 * coat.away(NECK + Vec3::new(s, 0., c) * r).max(0.);
            }
            r
        });
        Self {
            collar,
            full,
            low,
            thin,
        }
    }

    fn away(&self, p: Vec3) -> f32 {
        let q = p - NECK;
        let r = q.x.hypot(q.z);
        let around = q.x.atan2(q.z);
        let at = around.rem_euclid(TAU) / TAU * ROUND as f32;
        let k = at as usize % ROUND;
        let collar = mix(self.collar[k], self.collar[(k + 1) % ROUND], at.fract());
        let front = around.cos().max(0.).powi(2);
        let mut d = f32::MAX;
        for (rise, out, seed) in [(-0.013, 0.006, 0.3), (0.017, 0.000, 2.4)] {
            let turn = Vec2::new(around.sin(), around.cos());
            let slack = noise(turn * 2. + Vec2::new(seed, 5.)) - 0.5;
            let fat = (0.0205 + 0.011 * slack + 0.006 * front * self.low / 0.03) * self.full;
            let high = rise + 0.010 * (around + seed).sin() - self.low * front;
            let v = Vec2::new(
                r - collar - out - 0.45 * fat - 0.5 * self.low * front,
                (q.y - high) / 1.25,
            );
            // Creases run along it and wander.
            let a = v.y.atan2(v.x);
            let crease = 0.0034 * (a * 4. + around * 2.3 + seed + 3. * slack).sin();
            d = blend(d, v.length() - fat - crease * self.full, 0.006);
        }
        if self.thin {
            let turn = 0.0022 * (q.y * 260. + around * 2.).sin();
            let cloth = Vec2::new(r - collar - 0.004, (q.y - 0.001).abs() - 0.022);
            let cloth = cloth.max(Vec2::ZERO).length() + cloth.x.max(cloth.y).min(0.);
            d = blend(d, cloth - 0.006 - turn, 0.012);
        }
        d * 0.85
    }
}

fn make(w: &Wearer) -> Piece {
    let style = w.style(Part::Scarf);
    if style == 0 {
        return Piece::default();
    }
    let (form, coat) = (w.form, w.coat());
    let (full, low) = match style {
        LOOP => (1.28, 0.034),
        BANDANA => (0.60, 0.004),
        _ => (1., 0.010),
    };
    let wrap = Wrap::new(coat, full, low, style == BANDANA);
    let (gap, target) = match w.detail {
        Detail::Close => (0.0105, 1450),
        Detail::Near => (0.016, 560),
        Detail::Middle => (0.020, 460),
        Detail::Far => (0.042, 120),
    };
    // What hangs from it takes its share.
    let target = match style {
        LOOP => target,
        BANDANA => target / 2,
        _ => target * 6 / 10,
    };
    let field = |p: Vec3| {
        let mut d = wrap.away(p);
        if style == LONG || style == BANDANA {
            // The knot from which the tails go, behind the left shoulder.
            let small = if style == LONG { 1. } else { 0.62 };
            let knot = limb(
                p,
                Vec3::new(0.085, 1.590, -0.090),
                Vec3::new(0.118, 1.560, -0.100),
                0.024 * small,
                0.027 * small,
            );
            d = blend(d, knot, 0.012);
        }
        d
    };
    let x = lines(-0.20, 0.20, |_| gap);
    let y = lines(1.48, 1.67, |_| gap);
    let z = lines(-0.20, 0.20, |_| gap);
    let mut skin = Skin::net([&x, &y, &z], &field);
    let hidden = |p: Vec3| -coat.away(p) - 0.006;
    skin.cut(&field, &hidden);
    skin.thin(target, |_| 1.);
    skin.rest(&field);
    skin.soften(&field, gap * 0.5);
    let corner = |p: Vec3, n: Vec3| {
        let mut c = Corner::new(p, n, Slot::Scarf, form.trunk_hold(p));
        let h = 0.022;
        let own = (field(p + n * h).min(coat.away(p + n * h) + 0.004) / h).clamp(0., 1.);
        c.open = mix(0.42, 1., own);
        c.trim = -0.2;
        c.loose = 0.4;
        c.snow = 0.8;
        c
    };
    let mut out = Piece::from_skin(
        &skin,
        |_| 0,
        &[0.13 * TAU],
        |p, n, _| {
            let mut c = corner(p, n);
            let q = p - NECK;
            // The ribs of the knitting run round the neck.
            c.cloth = Vec2::new(q.y * 1.4 + q.x.hypot(q.z), q.x.atan2(q.z) * 0.13);
            if style == BANDANA {
                c.cloth = Vec2::new(q.x.atan2(q.z) * 0.13, p.y);
            }
            c
        },
    );
    match style {
        LONG => tails(w, &mut out, [4.7, 3.2], 1.),
        BANDANA => {
            point(w, &mut out);
            // The corners that are tied. Thin, and as long as a finger.
            tails(w, &mut out, [0.80, 0.60], 0.75);
        }
        _ => {}
    }
    out.sized(form)
}

/// Two tails of different length, one behind the other. They follow the bones that
/// the wind moves. `ends` is how many bones long each is.
fn tails(w: &Wearer, out: &mut Piece, ends: [f32; 2], wide: f32) {
    let size = wide;
    const BONES: [Bone; 4] = [Bone::Scarf0, Bone::Scarf1, Bone::Scarf2, Bone::Scarf3];
    // The size comes at the end, so the bones have to go back to 1.80 m.
    let joints = BONES.map(|b| {
        let p = w.skeleton.bind[b.idx()].p.as_vec3();
        let foot = Vec3::Y * 0.14;
        (p - foot) / w.form.scale + foot
    });
    let along = |t: f32| {
        let i = (t as usize).min(2);
        joints[i].lerp(joints[i + 1], t - i as f32)
    };
    let start = Vec3::new(0.112, 1.560, -0.105);
    let across = Vec3::new(0.80, 0.42, 0.42).normalize();
    let up = Vec3::new(-0.25, 0.80, -0.55).normalize();
    // Short, thin ends need fewer places to bend than the long ones.
    let (rows, cols) = match (w.detail, size < 1.) {
        (Detail::Close, false) => (17, 10),
        (Detail::Near, false) => (12, 6),
        (Detail::Middle, false) => (10, 6),
        (Detail::Far, false) => (5, 4),
        (Detail::Close, true) => (5, 8),
        (Detail::Near, true) => (4, 6),
        (Detail::Middle, true) => (3, 4),
        (Detail::Far, true) => (2, 3),
    };
    for (end, side) in [(ends[0], 0.), (ends[1], 1.)] {
        let base = out.corners.len() as u32;
        for r in 0..=rows {
            let t = r as f32 / rows as f32 * end;
            let middle = start.lerp(along(t.max(0.6)), step(0., 0.8, t));
            // Cut off at a slant, the corners of a square come to a point.
            let point = if size < 1. {
                step(end, end - 0.9, t).max(0.15)
            } else {
                1.
            };
            let wide = mix(0.024, 0.055, step(0., 1.3, t)) * size.sqrt() * point;
            // Thick at the knot, and not much more than two layers at the end.
            let thick = mix(0.017, 0.0055, step(0., 1.1, t)) * size;
            let last = (end - t) * 0.12;
            for k in 0..cols {
                let (s, c) = (k as f32 / cols as f32 * TAU).sin_cos();
                let u = c;
                let ripple = 0.012 * (t * 3.1 + side * 2.).sin() * step(0.4, 1.5, t)
                    + 0.009 * (u * 2.6 + t * 1.3 + side).sin();
                let shift = u * wide + side * 0.030 * step(0.3, 1.5, t);
                let p = middle + across * shift + up * (ripple - side * 0.020 + s * thick);
                let n = (across * (c * thick) + up * (s * wide)).normalize_or(up);
                let share = |i: f32| (1. - (t - 0.15 - i).abs()).max(0.);
                let hold = Hold::of(&[
                    (Bone::Spine3, step(0.55, 0.05, t) * 0.9),
                    (BONES[0], share(0.) + 0.001),
                    (BONES[1], share(1.)),
                    (BONES[2], share(2.)),
                    (BONES[3], if t > 3.15 { 1. } else { share(3.) }),
                ]);
                let mut corner = Corner::new(p, n, Slot::Scarf, hold);
                corner.cloth = Vec2::new(u * wide, t * 0.11);
                // Bands near the end.
                corner.second = (0.030 - (last - 0.075).abs()).max(0.012 - (last - 0.135).abs());
                corner.trim = 0.022 - last;
                (corner.loose, corner.snow) = (0.35, 0.5);
                corner.open = mix(0.65, 1., step(-0.5, 0.5, s));
                out.corners.push(corner);
            }
        }
        for r in 0..rows {
            for k in 0..cols {
                let next = (k + 1) % cols;
                let at = |r: u32, k: u32| base + r * cols + k;
                out.tris.push([at(r, k), at(r, next), at(r + 1, next)]);
                out.tris.push([at(r, k), at(r + 1, next), at(r + 1, k)]);
            }
        }
        let last = base + rows * cols;
        for k in 1..cols - 1 {
            out.tris.push([last, last + k, last + k + 1]);
        }
    }
}

/// The front of a folded square, its point on the chest.
fn point(w: &Wearer, out: &mut Piece) {
    let (form, coat) = (w.form, w.coat());
    let (gap, target) = match w.detail {
        Detail::Close => (0.012, 420),
        Detail::Near => (0.018, 150),
        Detail::Middle => (0.022, 120),
        Detail::Far => (0.042, 30),
    };
    // It hangs from both sides of the neck in slack folds that meet in the middle.
    let field = |p: Vec3| {
        // Its upper edge lies flat under what goes round the neck.
        let hang = step(1.44, 1.54, p.y) * step(1.590, 1.565, p.y);
        let fold = ((p.y - 1.40 - 0.75 * p.x.abs()) * 105.).sin();
        coat.away(p)
            - 0.007
            - 0.007 * hang
            - 0.0045 * fold * step(0.012, 0.035, p.x.abs())
            - 0.004 * bump(p.x / 0.03)
    };
    let hem = |p: Vec3| 0.70 * (1.440 + 1.02 * p.x.abs() - p.y);
    let beyond = |p: Vec3| hem(p).max(p.y - 1.592).max(0.02 - p.z);
    let x = lines(-0.17, 0.17, |_| gap);
    let y = lines(1.42, 1.61, |_| gap);
    let z = lines(0., 0.20, |_| gap);
    let mut skin = Skin::net([&x, &y, &z], &field);
    skin.cut(&field, &beyond);
    skin.thin(target, |_| 1.);
    skin.rest(&field);
    let corner = |p: Vec3, n: Vec3| {
        let mut c = Corner::new(p, n, Slot::Scarf, coat::hold(form, p));
        c.open = mix(0.6, 1., step(1.58, 1.52, p.y));
        c.cloth = Vec2::new(p.x, p.y);
        // A border along the hem.
        c.second = 0.010 + hem(p);
        (c.trim, c.loose, c.snow) = (-0.2, 0.3, 0.6);
        c
    };
    out.add(Piece::from_skin(
        &skin,
        |_| 0,
        &[10.],
        |p, n, _| corner(p, n),
    ));
    out.rim(&skin, &beyond, [0.003, 0.012], |p, n, _| corner(p, n));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_bandanas_keep_their_dyes_and_knit_only_the_flakes() {
        let mut look = Look::default();
        look.part_mut(Part::Scarf).style = BANDANA;
        for (pattern, weave) in [
            (Pattern::Flakes, Weave::Knit),
            (Pattern::Plaid, Weave::Shell),
            (Pattern::Plain, Weave::Shell),
            (Pattern::Stripes, Weave::Shell),
        ] {
            look.part_mut(Part::Scarf).pattern = pattern;
            let saved = Look::from_code(&look.code()).unwrap();
            let expected = Material::of(look.part(Part::Scarf), weave)
                .cloth()
                .folds(0.0022);
            assert_eq!(
                paint(&saved, &Form::new(saved.body)),
                [(Slot::Scarf, expected)]
            );
        }
    }
}
