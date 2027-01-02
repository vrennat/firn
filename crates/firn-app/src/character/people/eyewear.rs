//! Goggles, before the eyes or pushed up, and sunglasses.

use super::body::{Form, SIDES};
use super::field::{bump, egg, limb, mix, step};
use super::hats::{self, on_head};
use super::material::{Material, Slot, Weave};
use super::net::settle;
use super::sew::{Corner, Piece, path};
use super::{Detail, Kind, Style, Wearer};
use super::{cover, face, hair, head};
use crate::character::look::{Look, Part};
use glam::{Quat, Vec2, Vec3};
use std::f32::consts::{PI, TAU};

const SHIELD: u8 = 0;
const CLASSIC: u8 = 1;
const SHADES: u8 = 2;
const UP: u8 = 3;
pub const NONE: u8 = 4;

pub const KIND: Kind = Kind {
    styles: &[
        Style {
            name: "Shield",
            like: SHIELD,
        },
        Style {
            name: "Classic",
            like: CLASSIC,
        },
        Style {
            name: "Shades",
            like: SHADES,
        },
        Style {
            name: "Goggles up",
            like: UP,
        },
        Style {
            name: "None",
            like: NONE,
        },
    ],
    pieces: &[(
        &[Part::Headwear, Part::Eyewear, Part::Hair, Part::Face],
        make,
    )],
    paint,
};

/// Whether nobody sees the eyes.
pub fn over_eyes(w: &Wearer) -> bool {
    // At either spacing limit one can see past the rim of sunglasses
    // from the side, or past the bridge from straight ahead.
    sealed(w) || (w.style(Part::Eyewear) == SHADES && w.form.sculpt.extension(3) == 0.)
}

/// Whether goggles lie on the face from the cheeks to the brow.
pub fn sealed(w: &Wearer) -> bool {
    matches!(w.style(Part::Eyewear), SHIELD | CLASSIC)
}

fn paint(look: &Look, _: &Form) -> Vec<(Slot, Material)> {
    let [lens, frame, strap] = look.part(Part::Eyewear).dyes.map(|d| d.linear());
    vec![
        (
            Slot::Lens,
            Material::new([lens, frame, strap], Weave::Mirror),
        ),
        (
            Slot::Frame,
            Material::new([frame, strap, lens], Weave::Smooth).gloss(0.3),
        ),
        (
            Slot::Strap,
            Material::new([strap, strap, frame], Weave::Knit).folds(0.),
        ),
    ]
}

/// The shape of a pair of goggles.
struct Make {
    /// How far the glass goes around to each side, rad, and up and down, m.
    wide: f32,
    high: f32,
    /// How round it is across, m, and how square its outline.
    round: f32,
    square: f32,
    /// How wide the frame is around the glass, as a share of it.
    frame: f32,
}

const MODERN: Make = Make {
    wide: 1.10,
    high: 0.0435,
    round: 0.1010,
    square: 2.8,
    frame: 0.045,
};
/// Smaller and flatter glass in a thick frame.
const OLD: Make = Make {
    wide: 0.86,
    high: 0.0350,
    round: 0.1085,
    square: 2.5,
    frame: 0.130,
};

impl Make {
    /// A point of the glass. `u` goes across from -1 to 1, `v` up; `lift` out.
    fn glass(&self, u: f32, v: f32, lift: f32) -> (Vec3, Vec3) {
        let (s, c) = (u * self.wide).sin_cos();
        let r = self.round - 0.0075 * v * v;
        // Domed more than it is, so that it shows sky, ridge and snow one over the other.
        let n = Vec3::new(s, 0.66 * v, c).normalize();
        let ahead = 0.1225 - self.round * 1.03;
        let p = Vec3::new(s * r * 0.965, 1.7285 + self.high * v, ahead + c * r * 1.03);
        (p + n * lift, n)
    }

    /// The outline of the glass: a rounded bar with a notch for the nose.
    fn outline(&self, a: f32) -> Vec2 {
        let (s, c) = a.sin_cos();
        let k = self.square;
        let mut q = Vec2::new(s, c) * (s.abs().powf(k) + c.abs().powf(k)).powf(-1. / k);
        if q.y < 0. {
            q.y *= 1. - 0.40 * bump(q.x / 0.34) - 0.10 * step(0.55, 1., q.x.abs());
        } else {
            q.y *= 1. - 0.05 * bump(q.x / 0.5);
        }
        q
    }
}

fn make(w: &Wearer) -> Piece {
    match w.style(Part::Eyewear) {
        NONE => Piece::default(),
        SHADES => shades(w),
        CLASSIC => goggles(w, &OLD),
        _ => goggles(w, &MODERN),
    }
}

/// What a strap or a frame lies on: the hat, a cover over the face, and hair where they
/// leave it free. It is on them well before their edges, which come through it otherwise.
fn under(w: &Wearer, p: Vec3) -> f32 {
    let half = Vec3::new(0.0815, 0.120, 0.1045) + Vec3::splat(hair::thick(w) * 0.001);
    let mut d = egg(p, Vec3::new(0., 1.735, -0.004), half);
    let mut over = |outside: f32, bare: f32| {
        d = d.min(mix(1., outside, step(0.032, 0.008, bare)));
    };
    if !face::free(w) {
        over(cover::away(w, p), cover::past(w, p));
    }
    let hat = w.style(Part::Headwear);
    if hat != hats::NONE {
        // A hard shell stands off: the strap goes straight from the frame to it.
        let past = if hats::padded(w) { 0.014 } else { 0. };
        over(hats::outside(hat, p), hats::bare(hat, p) - past);
    }
    d
}

fn goggles(w: &Wearer, kind: &Make) -> Piece {
    let up = w.style(Part::Eyewear) == UP;
    let (rings, cols) = match w.detail {
        Detail::Close => (4, 40),
        Detail::Near => (3, 26),
        Detail::Middle => (2, 18),
        Detail::Far => (1, 10),
    };
    let mut out = Piece::default();
    // Glass, from the middle out.
    let look = |p: Vec3, n: Vec3| {
        let mut c = on_head(p, n, Slot::Lens);
        c.snow = 0.12;
        c
    };
    let (p, n) = kind.glass(0., 0.05, 0.);
    let centre = out.push(look(p, n));
    for r in 1..=rings {
        let t = r as f32 / rings as f32;
        for k in 0..cols {
            let q = kind.outline(k as f32 / cols as f32 * TAU) * t;
            let (p, n) = kind.glass(q.x * 0.985, mix(0.05, q.y * 0.985, t), 0.);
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
    let f = kind.frame;
    let rows: [(f32, f32, f32, f32); 7] = [
        (0.950, -0.0020, 0.7, -0.7),
        (0.965, 0.0040, 0.9, -0.4),
        (1.000 + 0.2 * f, 0.0060, 1.0, 0.1),
        (1.000 + f, 0.0030, 0.5, 0.9),
        (1.015 + f, -0.0080, 0.0, 1.0),
        (1.005 + f, -0.0085, 0.0, 1.0),
        (0.985 + f, -0.0400, -0.1, 1.0),
    ];
    let base = out.corners.len() as u32;
    for k in 0..cols {
        let q = kind.outline(k as f32 / cols as f32 * TAU);
        for (r, (size, lift, face, wall)) in rows.into_iter().enumerate() {
            let (p, n) = kind.glass(q.x * size, q.y * mix(1., size, 1.6), lift);
            let (o, _) = kind.glass(q.x * (size + 0.1), q.y * (size + 0.1), lift);
            let away = (o - p).normalize_or(n);
            let slot = if r < 5 { Slot::Frame } else { Slot::Lining };
            let mut c = on_head(p, (n * face + away * wall).normalize(), slot);
            c.open = if r < 5 { 0.95 } else { 0.4 };
            c.snow = 0.3;
            out.corners.push(c);
        }
    }
    let across = rows.len() as u32;
    for k in 0..cols as u32 {
        let (a, b) = (base + k * across, base + (k + 1) % cols as u32 * across);
        for r in (0..across - 1).filter(|r| *r != 4) {
            out.tris.push([a + r, b + r + 1, a + r + 1]);
            out.tris.push([a + r, b + r, b + r + 1]);
        }
    }
    const TILT: f32 = -0.62;
    if up {
        // Turned up round the middle of the head, and out until the foam lies on the hat
        // or the hair.
        let turn = Quat::from_rotation_x(TILT);
        let middle = Vec3::new(0., 1.750, -0.012);
        for c in &mut out.corners {
            c.p = middle + turn * (c.p - middle);
            c.n = turn * c.n;
        }
        let ahead = turn * Vec3::Z;
        for _ in 0..12 {
            let foam = (0..cols).map(|k| out.corners[base as usize + k * rows.len() + 5].p);
            let deep = foam.map(|p| under(w, p)).fold(f32::MAX, f32::min);
            if deep.abs() < 0.0005 {
                break;
            }
            out.corners.iter_mut().for_each(|c| c.p -= ahead * deep);
        }
    } else if w.style(Part::Eyewear) == SHIELD && face::free(w) {
        // The shallow notch rests on the bridge, or on a very long nose. Seat the frame and glass
        // together before attaching the strap to the hinges.
        let long = (4. * w.form.sculpt.offset(14) - 3.).max(0.);
        let rise = 0.0045 * w.form.sculpt.offset(7).max(0.) + 0.006 * long;
        for c in &mut out.corners {
            c.p.z += rise;
        }
    }
    // The strap from hinge to hinge behind the head.
    let count = match w.detail {
        Detail::Close => 34,
        Detail::Near => 20,
        Detail::Middle => 12,
        Detail::Far => 7,
    };
    let sew_to_rim = up || w.style(Part::Headwear) == hats::HOOD;
    let hinge = |side: f32, row: usize| {
        let at = |j: usize| {
            let k = if side > 0. { j } else { cols - j };
            out.corners[base as usize + k * rows.len() + row].p
        };
        // Coarser rims straddle the temple. Using just one of those
        // samples puts the end of the strap above the hinge.
        if sew_to_rim {
            at(cols / 4).lerp(at(cols.div_ceil(4)), 0.5)
        } else {
            at(cols / 4)
        }
    };
    let start = hinge(1., 4);
    let from = start.x.atan2(start.z + 0.012);
    let mut around: Vec<Vec3> = (0..count)
        .map(|i| {
            let a = mix(from, TAU - from, i as f32 / (count - 1) as f32);
            // Down from goggles that are up, and to the clip of a helmet.
            let behind = 1.7275 + 0.012 * bump((a - PI) / 1.5);
            let y = mix(
                start.y,
                behind,
                step(from, from + if up { 0.9 } else { 1.5 }, PI - (a - PI).abs()),
            );
            Vec3::new(a.sin() * 0.108, y, -0.012 + a.cos() * 0.135)
        })
        .collect();
    // It goes straight from the frame to where it meets what is under it.
    let far = (count / 8).max(1);
    let straps = [1., -1.].map(|side: f32| {
        let on = around[if side > 0. { far } else { count - 1 - far }];
        let on = settle(&|p| under(w, p), on, 0.08).0;
        // A raised frame stands off the hat. Carry the band under its rim.
        let hinge = hinge(side, 4);
        let sewn = if up { 0.024 } else { 0.010 };
        (hinge + (hinge - on).normalize_or(Vec3::Z) * sewn, on)
    });
    (around[0], around[count - 1]) = (straps[0].0, straps[1].0);
    let lies = |p: Vec3| {
        // As a ribbon, as high as the strap.
        let free = straps.map(|(a, b)| {
            let way = (b - a).with_y(0.);
            let t = ((p - a).dot(way) / way.length_squared()).clamp(0., 1.);
            let high = (p.y - a.lerp(b, t).y).clamp(-0.017, 0.017);
            limb(p - Vec3::Y * high, a, b, 0.0015, 0.0015)
        });
        under(w, p).min(free[0]).min(free[1])
    };
    let ends = [1., -1.].map(|side| hinge(side, 3).lerp(hinge(side, 4), 0.5));
    let band = out.corners.len();
    out.band(
        &lies,
        &around,
        // It narrows to the hinges.
        |t| mix(0.0125, 0.0185, step(0.05, 0.20, t.min(1. - t))),
        0.0028,
        false,
        |p, n, at| {
            let mut c = on_head(p, n, Slot::Strap);
            c.cloth = Vec2::new(at.x, at.y);
            c.trim = 0.0030 - (at.x.abs() - 0.0105).abs();
            c
        },
    );
    if sew_to_rim {
        // A band normally sinks its ends into the cloth. Over a hood or
        // forehead, sew them across the full width into the frame wall.
        let across = if up {
            Quat::from_rotation_x(TILT) * Vec3::Y
        } else {
            Vec3::Y
        };
        let strap = &mut out.corners[band..];
        let last = strap.last().unwrap().cloth.y;
        for c in strap {
            if c.cloth.y == 0. || c.cloth.y == last {
                c.p = ends[usize::from(c.cloth.y == last)] + across * c.cloth.x;
            }
        }
    }
    out.sized_head(w.form)
}

/// Sunglasses: two dark glasses in a thin frame that goes over the ears.
fn shades(w: &Wearer) -> Piece {
    let mut out = Piece::default();
    // The frame rests on the bridge and cheeks. Opening the lids or
    // pushing the eyes together must not fold the glass into the nose.
    let mut fit = w.form.face;
    fit.eye_height = 1.;
    let spread = w.form.sculpt.extension(3);
    fit.eyes[2] *= 1. + spread.min(0.);
    let clearance = 3.5 * spread.max(0.);
    let (cols, rings) = match w.detail {
        Detail::Close => (22, 2),
        Detail::Near => (16, 2),
        Detail::Middle => (10, 1),
        Detail::Far => (6, 1),
    };
    // One bent face for both, mm: ahead of the brows and the lashes.
    let bent = |x: f32, y: f32, lift: f32| {
        let z = 103.5 - 29. * (x.abs() / 68.).powf(2.3) - 0.10 * (72. - y);
        let slant = 29. * 2.3 / 68. * (x.abs() / 68.).powf(1.3) * x.signum();
        let n = Vec3::new(slant, 0.10, 1.).normalize();
        (
            head::at(
                fit.moved(Vec3::new(x.abs(), y, z)) * Vec3::new(x.signum(), 1., 1.)
                    + n * (lift + clearance),
            ),
            n,
        )
    };
    for side in SIDES {
        let outline = |a: f32, size: f32| {
            let (s, c) = a.sin_cos();
            let k = (s.abs().powf(2.7) + c.abs().powf(2.7)).powf(-1. / 2.7) * size;
            let (u, v) = (c * k, s * k);
            // Lower and narrower to the nose, straight above.
            let wide = 28.5 - 3.5 * step(0.2, -1., v);
            Vec2::new(
                (37. + u * wide) * side,
                70. + v * if v > 0. { 18. } else { 21.5 } + 2. * u * step(-1., 1., v),
            )
        };
        let turned = |t: [u32; 3]| if side > 0. { t } else { [t[0], t[2], t[1]] };
        let q = outline(0., 0.);
        let (p, n) = bent(q.x, q.y, 0.);
        let middle = out.push(on_head(p, n, Slot::Lens));
        for r in 1..=rings {
            for k in 0..cols {
                let q = outline(k as f32 / cols as f32 * TAU, r as f32 / rings as f32);
                let (p, n) = bent(q.x, q.y, 0.);
                // Domed like any glass.
                let n = (n + Vec3::new(q.x - 37. * side, q.y - 70., 0.) * 0.006).normalize();
                out.push(on_head(p, n, Slot::Lens));
            }
        }
        let id = |r: usize, k: usize| middle + 1 + ((r - 1) * cols + k % cols) as u32;
        for k in 0..cols {
            out.tris.push(turned([middle, id(1, k), id(1, k + 1)]));
            for r in 1..rings {
                out.tris
                    .push(turned([id(r, k), id(r + 1, k), id(r + 1, k + 1)]));
                out.tris
                    .push(turned([id(r, k), id(r + 1, k + 1), id(r, k + 1)]));
            }
        }
        // The rim.
        let ring: [(f32, f32, f32, f32); 4] = [
            (0.955, 0.4, 0.6, -1.),
            (0.985, 1.9, 1., -0.2),
            (1.045, 1.7, 0.8, 0.7),
            (1.060, -2.2, -0.2, 1.),
        ];
        let base = out.corners.len() as u32;
        for k in 0..cols {
            let a = k as f32 / cols as f32 * TAU;
            for (size, lift, face, wall) in ring {
                // Heavier along the top.
                let more = 1. + 0.035 * step(0.2, 0.9, a.sin()) * step(1., 1.04, size);
                let q = outline(a, size * more);
                let (p, n) = bent(q.x, q.y, lift);
                let away = Vec3::new(a.cos() * side, a.sin(), 0.);
                let c = on_head(p, (n * face + away * wall).normalize(), Slot::Frame);
                out.corners.push(c);
            }
        }
        for k in 0..cols as u32 {
            let (a, b) = (base + k * 4, base + (k + 1) % cols as u32 * 4);
            for r in 0..3 {
                out.tris.push(turned([a + r, a + r + 1, b + r + 1]));
                out.tris.push(turned([a + r, b + r + 1, b + r]));
            }
        }
        // The arm: back along the temple, over the ear and down behind it.
        if w.detail == Detail::Far {
            continue;
        }
        let hinge = bent(66.5 * side, 80., -1.).0;
        let mut stops = vec![
            hinge,
            head::at(Vec3::new(72.5 * side, 80., 44.)),
            head::at(Vec3::new(77. * side, 82., 10.)),
        ];
        if !hats::closed(w) {
            stops.extend([
                head::at(Vec3::new(77.5 * side, 82., -12.)),
                head::at(Vec3::new(76. * side, 74., -26.)),
            ]);
        }
        let arm: Vec<(Vec3, Vec3, f32)> = path(&stops, 9)
            .into_iter()
            .map(|p| (p, Vec3::new(side, 0.12, 0.05), 0.0030))
            .collect();
        out.lock(&arm, 0.35, |p, n, _| on_head(p, n, Slot::Frame));
    }
    // The bridge.
    let bridge: Vec<(Vec3, f32)> = [-10.5f32, -4., 4., 10.5]
        .map(|x| (bent(x, 79. + 2. * bump(x / 11.), 0.4).0, 0.0019))
        .to_vec();
    out.cord(&bridge, 5, |p, n, _| Corner {
        snow: 0.1,
        ..on_head(p, n, Slot::Frame)
    });
    out.sized_head(w.form)
}
