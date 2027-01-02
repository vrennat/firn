//! What is worn on the head: helmets, knitted hats, a cap and the hood of the jacket.
//!
//! In millimetres on the head as `head.rs`, but for what other files ask, which is in
//! metres on the 1.80 m skier.

use super::body::{Form, Hold, SIDES};
use super::field::{blend, bump, curve, egg, limb, mix, noise, step};
use super::head;
use super::material::{Material, RUBBER, Slot, Weave, shade};
use super::net::{Skin, lines, settle, slope};
use super::scalp::around;
use super::sew::{Corner, Piece, path};
use super::{Detail, Kind, Style, Wearer, cover, face};
use crate::character::look::{Look, Part};
use crate::character::skeleton::Bone;
use glam::{Quat, Vec2, Vec3};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

const HELMET: u8 = 0;
const VISOR: u8 = 1;
const BEANIE: u8 = 2;
const BOBBLE: u8 = 3;
const CAP: u8 = 4;
pub const HOOD: u8 = 5;
pub const NONE: u8 = 6;

pub const KIND: Kind = Kind {
    styles: &[
        Style {
            name: "Dome",
            like: HELMET,
        },
        Style {
            name: "Visor",
            like: VISOR,
        },
        Style {
            name: "Beanie",
            like: BEANIE,
        },
        Style {
            name: "Bobble",
            like: BOBBLE,
        },
        Style {
            name: "Cap",
            like: CAP,
        },
        Style {
            name: "Hood",
            like: HOOD,
        },
        Style {
            name: "None",
            like: NONE,
        },
    ],
    pieces: &[
        (&[Part::Headwear, Part::Face], make),
        (
            &[Part::Headwear, Part::Jacket, Part::Pack, Part::Gloves],
            hood,
        ),
    ],
    paint,
};

/// Whether there is a hat, which presses the hair.
pub fn worn(w: &Wearer) -> bool {
    w.style(Part::Headwear) != NONE
}

/// Whether it goes down over the ears.
pub fn closed(w: &Wearer) -> bool {
    !matches!(w.style(Part::Headwear), CAP | NONE)
}

fn paint(look: &Look, form: &Form) -> Vec<(Slot, Material)> {
    let choice = look.part(Part::Headwear);
    let [main, second, trim] = choice.dyes.map(|d| d.linear());
    let fitted = |m: Material| m.fit(form.up(1.665), form.up(1.870));
    match choice.style {
        HELMET | VISOR => {
            // Its stripe has the colour of the trim where the second is on the shell below.
            let stripe = if choice.style == VISOR { trim } else { second };
            let shell = Material::new([main, second, stripe], Weave::Smooth).hard(choice.pattern);
            // Pads and webbing, dark whatever the shell is.
            let pad = shade(trim, 0.6);
            vec![
                (Slot::Head, fitted(shell.gloss(0.54))),
                (
                    Slot::HeadTrim,
                    Material::new([pad, shade(RUBBER, 0.8), pad], Weave::Shell)
                        .gloss(0.05)
                        .folds(0.),
                ),
            ]
        }
        BEANIE | BOBBLE => vec![
            (
                Slot::Head,
                fitted(Material::of(choice, Weave::Knit).folds(0.002)),
            ),
            (
                Slot::HeadTrim,
                Material::plain(trim, Weave::Fleece).folds(0.),
            ),
        ],
        // The hood has the cloth of the jacket.
        HOOD => vec![],
        _ => vec![
            (
                Slot::Head,
                fitted(Material::of(choice, Weave::Shell).folds(0.0012)),
            ),
            (
                Slot::HeadTrim,
                Material::plain(trim, Weave::Shell).folds(0.),
            ),
        ],
    }
}

pub const HEAD: Hold = Hold::one(Bone::Head);

pub fn on_head(p: Vec3, n: Vec3, slot: Slot) -> Corner {
    let mut c = Corner::new(p, n, slot, HEAD);
    c.snow = 0.6;
    c
}

/// A corner at `p` mm.
fn on(p: Vec3, n: Vec3, slot: Slot) -> Corner {
    on_head(head::at(p), n, slot)
}

fn mm(p: Vec3) -> Vec3 {
    (p - head::at(Vec3::ZERO)) * 1000.
}

/// A rounded shape over the skull: how far it reaches from its middle, mm.
struct Shell {
    middle: Vec3,
    side: f32,
    up: f32,
    down: f32,
    front: f32,
    back: f32,
    /// 2 is an egg, more is squarer.
    round: f32,
}

const HARD: Shell = Shell {
    middle: Vec3::new(0., 100., -11.),
    side: 107.,
    up: 121.,
    down: 150.,
    front: 135.,
    back: 137.,
    round: 2.25,
};
const KNIT: Shell = Shell {
    middle: Vec3::new(0., 94., -2.),
    side: 85.,
    up: 108.,
    down: 140.,
    front: 113.,
    back: 110.,
    round: 2.2,
};
const CLOTH: Shell = Shell {
    middle: Vec3::new(0., 98., -2.),
    side: 85.,
    up: 105.,
    down: 140.,
    front: 112.,
    back: 109.,
    round: 2.2,
};

impl Shell {
    fn half(&self, q: Vec3) -> Vec3 {
        Vec3::new(
            self.side,
            if q.y > 0. { self.up } else { self.down },
            if q.z > 0. { self.front } else { self.back },
        )
    }

    fn away(&self, p: Vec3) -> f32 {
        let q = p - self.middle;
        let k = (q.abs() / self.half(q)).powf(self.round);
        let r = (k.x + k.y + k.z).powf(1. / self.round).max(1e-3);
        q.length() * (1. - 1. / r)
    }

    /// The place in a direction from the middle, and the way out there.
    fn on(&self, way: Vec3) -> (Vec3, Vec3) {
        let half = self.half(way);
        let k = (way.abs() / half).powf(self.round);
        let q = way / (k.x + k.y + k.z).powf(1. / self.round);
        let n = (q.abs() / half).powf(self.round - 1.) / half;
        let n = n * Vec3::new(q.x.signum(), q.y.signum(), q.z.signum());
        (self.middle + q, n.normalize())
    }

    /// The place `run` mm over the height `y`, at an angle from the face to the left, and
    /// how far it is from there to the top.
    fn above(&self, a: f32, y: f32, run: f32) -> (Vec3, Vec3, f32) {
        let (s, c) = a.sin_cos();
        let q = Vec3::new(s, y - self.middle.y, c);
        let half = self.half(q);
        let level = 1. - (q.y.abs() / half.y).powf(self.round);
        let wide = (s.abs() / half.x).powf(self.round) + (c.abs() / half.z).powf(self.round);
        let r = (level.max(0.01) / wide).powf(1. / self.round);
        let from = Vec3::new(s * r, q.y, c * r);
        let far = from.length();
        let from = from / far;
        let angle = from.angle_between(Vec3::Y);
        let t = run / far.midpoint(self.up);
        let (p, n) = self.on(from * (angle - t).sin() + Vec3::Y * t.sin());
        (p, n, angle * far.midpoint(self.up))
    }
}

/// Which shape a style has, how thick it is, mm, and the height of its lower edge by the
/// angle from the face, degrees.
fn cut(style: u8) -> (&'static Shell, f32, &'static [(f32, f32)]) {
    match style {
        HELMET | VISOR => (
            &HARD,
            12.,
            &[
                (0., 126.),
                (30., 125.),
                (44., 119.),
                (58., 101.),
                (72., 74.),
                (88., 52.),
                (108., 39.),
                (140., 26.),
                (180., 22.),
            ],
        ),
        CAP => (
            &CLOTH,
            4.,
            &[
                (0., 124.),
                (50., 118.),
                (90., 104.),
                (130., 84.),
                (180., 70.),
            ],
        ),
        _ => (
            &KNIT,
            5.,
            &[
                (0., 116.),
                (30., 112.),
                (55., 90.),
                (78., 55.),
                (98., 38.),
                (130., 30.),
                (180., 26.),
            ],
        ),
    }
}

/// How far a place is outside of the hat, filled.
pub fn outside(style: u8, p: Vec3) -> f32 {
    match style {
        NONE => 1.,
        HOOD => hood_away(p),
        BEANIE | BOBBLE => KNIT.away(mm(p)) * 0.001 - 0.005,
        _ => cut(style).0.away(mm(p)) * 0.001,
    }
}

/// The inside of it, which is what a head may fill.
pub fn lining(style: u8, p: Vec3) -> f32 {
    match style {
        HOOD => hood_away(p) + 0.009,
        BEANIE | BOBBLE => KNIT.away(mm(p)) * 0.001 + 0.001,
        _ => (cut(style).0.away(mm(p)) + cut(style).1) * 0.001,
    }
}

/// How far a place is beyond its edge: below it, or before the opening of a hood.
pub fn bare(style: u8, p: Vec3) -> f32 {
    match style {
        NONE => 1.,
        HOOD => opening(p),
        _ => edge(style, around(mm(p))) * 0.001 + 1.65 - p.y,
    }
}

/// Whether soft pads lie over the ears.
pub fn padded(w: &Wearer) -> bool {
    matches!(w.style(Part::Headwear), HELMET | VISOR)
}

/// Far away a hat is coarse and cuts deeper, so what is under it goes in farther.
pub fn deeper(w: &Wearer, under: &mut Piece) {
    if w.detail == Detail::Far {
        let hat = w.style(Part::Headwear);
        for c in &mut under.corners {
            c.p -= c.n * 0.010 * step(0.004, -0.010, bare(hat, c.p));
        }
    }
}

fn edge(style: u8, deg: f32) -> f32 {
    curve(cut(style).2, deg)
}

/// A place on the cloth or shell of a hat.
struct Place {
    /// Angle from the face to the left, rad.
    a: f32,
    /// From the lower edge, mm, and as a share of the way to the top.
    run: f32,
    t: f32,
    p: Vec3,
    n: Vec3,
}

/// The crown of a hat: rings at some distances from its edge and more up to the top, and
/// the edge turned in so that it has a thickness.
fn crown(
    style: u8,
    cols: usize,
    runs: &[f32],
    more: usize,
    corner: &dyn Fn(Place) -> Corner,
    out: &mut Piece,
) {
    let (shell, thick, _) = cut(style);
    let base = out.corners.len() as u32;
    let last = runs[runs.len() - 1];
    let rings = runs.len() + more;
    let foot = |a: f32| edge(style, a.abs().to_degrees());
    let angle = |k: usize| (k as f32 / cols as f32 * 2. - 1.) * PI;
    for r in 0..rings {
        for k in 0..=cols {
            let a = angle(k);
            let whole = shell.above(a, foot(a), 0.).2;
            let run = if r < runs.len() {
                runs[r]
            } else {
                mix(last, whole, (r + 1 - runs.len()) as f32 / more as f32)
            };
            let (p, n, _) = shell.above(a, foot(a), run.min(whole - 0.5));
            let t = run / whole;
            out.push(corner(Place { a, run, t, p, n }));
        }
    }
    let n = cols as u32 + 1;
    // The last ring is one place, or one looks in between its corners.
    let last = &mut out.corners[(base + (rings as u32 - 1) * n) as usize..];
    let by = 1. / last.len() as f32;
    let [p, way] = [|c: &Corner| c.p, |c: &Corner| c.n].map(|f| last.iter().map(f).sum::<Vec3>());
    for c in last {
        (c.p, c.n) = (p * by, way.normalize());
    }
    for r in 1..rings as u32 {
        for k in 0..n - 1 {
            let (a, b) = (base + (r - 1) * n + k, base + r * n + k);
            out.tris.push([a, a + 1, b + 1]);
            if r + 1 < rings as u32 {
                out.tris.push([a, b + 1, b]);
            }
        }
    }
    // From the edge around the thickness and up inside.
    let turned = out.corners.len() as u32;
    for k in 0..=cols {
        let a = angle(k);
        let first = out.corners[(base + k as u32) as usize];
        let (p, up) = (mm(first.p), first.n);
        let down = (p - mm(out.corners[(base + n) as usize + k].p)).normalize_or(Vec3::NEG_Y);
        for (r, (deep, below, way)) in [(0.35, 0.40, down + up * 0.4), (1., 0.1, down * 0.4 - up)]
            .into_iter()
            .enumerate()
        {
            let mut c = first;
            c.p = head::at(p - up * thick * deep + down * thick * below);
            c.n = way.normalize();
            c.open = [0.8, 0.4][r];
            out.push(c);
        }
        let (p, n, _) = shell.above(
            a,
            foot(a),
            if matches!(style, HELMET | VISOR) {
                80.
            } else {
                40.
            },
        );
        let mut c = on(p - n * (thick + 1.), -n, Slot::HeadTrim);
        c.open = 0.12;
        c.snow = 0.;
        out.push(c);
    }
    for k in 0..n - 1 {
        let row = |r: u32, k: u32| match r {
            0 => base + k,
            _ => turned + k * 3 + r - 1,
        };
        for r in 0..3 {
            let [a, b, c, d] = [row(r, k), row(r, k + 1), row(r + 1, k + 1), row(r + 1, k)];
            out.tris.extend([[a, c, b], [a, d, c]]);
        }
    }
}

/// A peak over the eyes, bent like the front of the hat. It begins at the height `y`.
struct Peak {
    y: f32,
    /// How far it goes around, rad, how far ahead, and how much it falls on the way.
    wide: f32,
    reach: f32,
    lean: f32,
    /// How much its sides hang, mm on 50 mm.
    bow: f32,
    thick: f32,
}

impl Peak {
    fn add(
        &self,
        style: u8,
        [cols, rows]: [usize; 2],
        corner: &dyn Fn(Vec3, Vec3, f32, Vec2) -> Corner,
        out: &mut Piece,
    ) {
        let shell = cut(style).0;
        let place = |u: f32, v: f32| {
            let a = u * self.wide;
            let (p, _, _) = shell.above(a, self.y, 0.);
            let long = self.reach * (1. - u.abs().powf(2.6)).max(0.).powf(0.6);
            let ahead = Vec3::new(p.x * 0.0030, 0., 1.).normalize();
            let inside = p - ahead * 6.;
            let bow = self.bow * (p.x / 50.).powi(2);
            inside + ahead * (long + 6.) * v - Vec3::Y * (self.lean * long * v + bow * v.sqrt())
        };
        for under in [false, true] {
            let base = out.corners.len() as u32;
            for r in 0..=rows {
                for k in 0..=cols {
                    let (u, v) = (k as f32 / cols as f32 * 2. - 1., r as f32 / rows as f32);
                    let p = place(u, v);
                    let (du, dv) = (
                        place(u + 0.02, v) - place(u - 0.02, v),
                        place(u, v + 0.02) - place(u, v - 0.02),
                    );
                    let n = dv.cross(du).normalize_or(Vec3::Y);
                    let n = if n.y < 0. { -n } else { n };
                    // Round at its rim, where both sides meet.
                    let rim = v.max(u.abs().powi(6));
                    let half = self.thick * 0.5 * (1. - rim.powi(4)).max(0.).sqrt();
                    let side = if under { -1. } else { 1. };
                    let flat = Vec3::new(p.x * 0.01, 0., 1.).normalize();
                    let way = (n * side + flat * step(0.8, 1., v)).normalize();
                    let from_rim = (1. - v) * self.reach;
                    let mut c = corner(p + n * half * side, way, from_rim, Vec2::new(p.x, p.z));
                    if under {
                        (c.open, c.snow) = (0.45, 0.);
                    }
                    out.push(c);
                }
            }
            let n = cols as u32 + 1;
            for r in 0..rows as u32 {
                for k in 0..n - 1 {
                    let (a, b) = (base + r * n + k, base + (r + 1) * n + k);
                    for [a, b, c] in [[a, b, b + 1], [a, b + 1, a + 1]] {
                        out.tris.push(if under { [a, c, b] } else { [a, b, c] });
                    }
                }
            }
        }
    }
}

fn make(w: &Wearer) -> Piece {
    let style = w.style(Part::Headwear);
    let mut out = Piece::default();
    match style {
        HELMET | VISOR => helmet(w, style, &mut out),
        BEANIE | BOBBLE => beanie(w, style, &mut out),
        CAP => cap(w, &mut out),
        _ => {}
    }
    out.sized_head(w.form)
}

/// Centres of the vents on the left half: across, along, half length, mm.
const VENTS: [(f32, f32, f32); 4] = [
    (21., 66., 25.),
    (26., 0., 30.),
    (23., -75., 27.),
    (59., 26., 31.),
];

fn helmet(w: &Wearer, style: u8, out: &mut Piece) {
    let (cols, runs, more): (usize, &[f32], usize) = match w.detail {
        Detail::Close => (48, &[0., 6., 26., 50.], 8),
        Detail::Near => (28, &[0., 6., 30.], 5),
        Detail::Middle => (20, &[0., 6.], 4),
        Detail::Far => (12, &[0.], 3),
    };
    let shell = |s: Place| {
        let mut c = on(s.p, s.n, Slot::Head);
        c.cloth = Vec2::new(s.a * 0.1, s.run * 0.001);
        // The upper shell ends in a line that rises to the back.
        let split = s.p.y - 121. + 0.13 * (s.p.z + 11.);
        c.seam = split * 0.001;
        c.second = if style == VISOR { -split } else { -200. } * 0.001;
        c.trim = (4.5 - s.run) * 0.001;
        c.open = 0.75 + 0.25 * s.n.y;
        c
    };
    crown(style, cols, runs, more, &shell, out);
    if style == VISOR {
        let size = match w.detail {
            Detail::Close => [18, 4],
            Detail::Near => [14, 3],
            _ => [6, 2],
        };
        let peak = Peak {
            y: 129.,
            wide: 0.92,
            reach: 30.,
            lean: 0.16,
            bow: 5.,
            thick: 4.,
        };
        peak.add(
            style,
            size,
            &|p, n, rim, at| {
                let mut c = on(p, n, Slot::Head);
                c.cloth = at * 0.001;
                c.second = 0.2;
                c.trim = (3. - rim) * 0.001;
                c.seam = 0.2;
                c
            },
            out,
        );
    }
    if w.detail != Detail::Far {
        for side in SIDES {
            pad(w, side, out);
        }
    }
    if !w.detail.small() {
        return;
    }
    let away = |p: Vec3| HARD.away(mm(p)) * 0.001;
    let last = if w.detail == Detail::Close { 5 } else { 3 };
    // Vents: dark slots with a crisp edge.
    for s in SIDES {
        for (x, z, long) in VENTS {
            let slot: Vec<Vec3> = (0..=last)
                .map(|i| {
                    let t = i as f32 / last as f32 * 2. - 1.;
                    head::at(Vec3::new(s * (x + 0.10 * t * long), 210., z + t * long))
                })
                .collect();
            let half = |t: f32| 0.0060 * (1. - (2. * t - 1.).powi(2) * 0.85).sqrt();
            out.band(&away, &slot, half, 0.0002, false, |p, n, _| {
                let mut c = on_head(p, n, Slot::HeadTrim);
                (c.second, c.open, c.snow) = (0.2, 0.30, 0.1);
                c
            });
        }
    }
    // The clip that holds the strap of the goggles.
    out.brick(
        head::at(Vec3::new(0., 88., -149.)),
        Quat::from_rotation_x(0.10),
        Vec3::new(0.011, 0.019, 0.005),
        0.002,
        |p, n| on_head(p, n, Slot::HeadTrim),
    );
    // It hardly shows on a cover from a few metres away.
    if w.detail == Detail::Close || face::free(w) {
        webbing(w, out);
    }
}

/// A soft pad over an ear, from under the shell down to the jaw.
fn pad(w: &Wearer, side: f32, out: &mut Piece) {
    /// Outline, from the front below up and around: ahead of the middle and up, mm.
    const LINE: [[f32; 2]; 10] = [
        [17., -38.],
        [27., -22.],
        [33., 6.],
        [32., 34.],
        [12., 40.],
        [-18., 40.],
        [-36., 32.],
        [-33., 2.],
        [-22., -26.],
        [-4., -42.],
    ];
    const RINGS: [(f32, f32, f32); 5] = [
        (0.97, -8., 0.3),
        (1., 3., 0.7),
        (0.93, 10.5, 1.),
        (0.66, 13.5, 1.),
        (0.30, 14.5, 1.),
    ];
    // Over a knitted cover where there is one.
    let room = if face::free(w) { 0. } else { 6. };
    let cols = match w.detail {
        Detail::Close => 24,
        Detail::Near => 12,
        _ => 8,
    };
    let line = |a: f32| {
        let t = a * LINE.len() as f32;
        let at = |i: usize| Vec2::from(LINE[i % LINE.len()]);
        let (i, f) = (t as usize, t.fract());
        let (a, b, c, d) = (at(i + LINE.len() - 1), at(i), at(i + 1), at(i + 2));
        b.lerp(c, f)
            + ((c - a) * 0.5 * (1. - f) - (d - b) * 0.5 * f + (c - b) * (2. * f - 1.))
                * f
                * (1. - f)
    };
    let place = |q: Vec2, out: f32| {
        let y = 36. + q.y;
        // It follows the jaw inward.
        let x = 73. + room - 0.24 * (40. - y).max(0.) - 0.05 * q.x.max(0.) + out;
        Vec3::new(x * side, y, -8. + q.x - 0.10 * q.y)
    };
    let base = out.corners.len() as u32;
    for (r, &(size, far, open)) in RINGS.iter().enumerate() {
        for k in 0..=cols {
            let edge = line((k % cols) as f32 / cols as f32);
            let q = edge * size;
            let lean = [1.4, 1.2, 0.8, 0.28, 0.12][r];
            let outward = Vec3::new(0., edge.y, edge.x).normalize();
            let n = (Vec3::X * side + outward * lean).normalize();
            let mut c = on(place(q, far), n, Slot::HeadTrim);
            c.cloth = q * 0.001;
            c.open = open * mix(0.45, 1., step(76., 56., 36. + q.y));
            // A seam a little inside of its edge.
            c.seam = if r < 2 {
                0.2
            } else {
                (edge.length() * (size - 1.) + 5.) * 0.001
            };
            c.snow = 0.3;
            out.push(c);
        }
    }
    let mut middle = on(place(Vec2::ZERO, 15.), Vec3::X * side, Slot::HeadTrim);
    (middle.cloth, middle.seam) = (Vec2::ZERO, 0.2);
    let middle = out.push(middle);
    let n = cols as u32 + 1;
    let turned = |t: [u32; 3]| if side > 0. { [t[0], t[2], t[1]] } else { t };
    for k in 0..n - 1 {
        for r in 0..RINGS.len() as u32 - 1 {
            let (a, b) = (base + r * n + k, base + (r + 1) * n + k);
            out.tris.push(turned([a, b, b + 1]));
            out.tris.push(turned([a, b + 1, a + 1]));
        }
        let a = base + (RINGS.len() as u32 - 1) * n + k;
        out.tris.push(turned([a, middle, a + 1]));
    }
}

/// Flat webbing from the pads under the chin, with its buckle.
fn webbing(w: &Wearer, out: &mut Piece) {
    let covered = !face::free(w);
    const HALF: [Vec3; 5] = [
        Vec3::new(75., 6., -4.),
        Vec3::new(64., -14., 7.),
        Vec3::new(50., -31., 21.),
        Vec3::new(30., -50., 45.),
        Vec3::new(0., -57., 61.),
    ];
    let count = if w.detail == Detail::Close { 19 } else { 13 };
    let along = |half: [Vec3; 5]| {
        let whole: Vec<Vec3> = (half.iter().copied())
            .chain(half[..4].iter().rev().map(|&p| p * Vec3::new(-1., 1., 1.)))
            .collect();
        path(&whole, count)
    };
    // It follows an edited face all the way, not only at the points above: the edge of a
    // jaw stands out between them.
    let (skull, face_point) = (w.form.skull(), w.form.face_point());
    let line: Vec<Vec3> = (along(HALF.map(|p| skull.moved(p))).into_iter())
        .zip(along(HALF))
        .map(|(p, middle)| {
            let half = Vec3::new(middle.x.abs(), middle.y, middle.z);
            let by = face_point(half) - skull.moved(half);
            p + by * Vec3::new(if middle.x < 0. { -1. } else { 1. }, 1., 1.)
        })
        .collect();
    let room = 0.0004 * (w.form.face.edge - skull.edge).max(0.);
    let mut stops = vec![];
    for &p in &line {
        let mut p = head::at(p);
        if covered {
            let (d, n, _) = slope(&|p| cover::away(w, p), p, 0.003);
            p += n * (0.003 - d).max(0.);
        }
        let q = mm(p);
        // Away from the neck and the jaw.
        let up = Vec3::new(q.x, (q.y - 10.) * 0.8, 34.).normalize();
        // A sharp edge would hide the upper border of the webbing from above.
        p += up * (room * step(4., -12., q.y));
        stops.push((p, up, 0.0085));
    }
    out.lock(&stops, 0.16, |p, n, at| {
        let mut c = on_head(p, n, Slot::HeadTrim);
        c.cloth = at;
        (c.open, c.snow) = (0.8, 0.1);
        c
    });
    // The buckle, a little to the right of the chin.
    let at = stops.len() * 2 / 3;
    let (p, up, _) = stops[at];
    let along = (stops[at + 1].0 - stops[at - 1].0).normalize();
    let side = up.cross(along).normalize();
    let turn = Quat::from_mat3(&glam::Mat3::from_cols(side, along, side.cross(along)));
    out.brick(p, turn, Vec3::new(0.0095, 0.014, 0.0035), 0.0015, |p, n| {
        let mut c = on_head(p, n, Slot::HeadTrim);
        c.second = 0.2;
        c
    });
}

fn beanie(w: &Wearer, style: u8, out: &mut Piece) {
    const CUFF: f32 = 46.;
    let (cols, runs, more): (usize, &[f32], usize) = match w.detail {
        Detail::Close => (44, &[0., 3., 24., 43., CUFF, 52.], 7),
        Detail::Near => (32, &[0., 3., 42., CUFF, 52.], 5),
        Detail::Middle => (18, &[0., 42., CUFF], 3),
        Detail::Far => (10, &[0., 44.], 2),
    };
    crown(
        style,
        cols,
        runs,
        more,
        &|s: Place| {
            let up = s.run - CUFF;
            let folded = step(1.5, -1.5, up);
            // The cuff is doubled. Above it the knit has room and leans back.
            let thick = mix(1., 5.5, step(0., 4., s.run)) * folded;
            let room = 7. * step(2., 30., up) * step(1., 0.6, s.t);
            let slack = 5.
                * step(0.35, 0.7, s.t)
                * (noise(Vec2::new(s.a.sin() * 1.9 + 3., s.a.cos() * 1.9 + s.t * 5.)) - 0.5);
            let top = if style == BOBBLE { 6. } else { 15. } * step(0.45, 1., s.t);
            let p = s.p + s.n * (thick + room + slack) + Vec3::new(0., 0.55, -0.65) * top;
            let mut c = on(p, s.n, Slot::Head);
            // The ribs run together at the top as they do in the hand.
            c.cloth = Vec2::new((s.a + PI) * 0.090, s.run * 0.001);
            c.second = -up * 0.001;
            c.open = mix(1., 0.62, bump((up - 2.5) / 6.)) * (0.8 + 0.2 * s.n.y);
            c.loose = 0.5 * step(4., 30., up);
            c.snow = 0.5 + 0.4 * s.t;
            c
        },
        out,
    );
    if style == BOBBLE {
        let (cols, rows) = match w.detail {
            Detail::Close => (16, 10),
            Detail::Near => (12, 7),
            Detail::Middle => (8, 5),
            Detail::Far => (5, 3),
        };
        pompom(Vec3::new(0., 229., -16.), 29., cols, rows, out);
    }
}

/// A ball of cut yarn.
fn pompom(middle: Vec3, r: f32, cols: usize, rows: usize, out: &mut Piece) {
    let base = out.corners.len() as u32;
    for i in 0..=rows {
        for k in 0..=cols {
            let (s, c) = ((k % cols) as f32 / cols as f32 * TAU).sin_cos();
            let (up, flat) = (i as f32 / rows as f32 * PI - FRAC_PI_2).sin_cos();
            let n = Vec3::new(s * flat, up, c * flat);
            let tuft = noise(Vec2::new(
                n.x * 4. + n.y * 3. + 9.,
                n.z * 4. - n.y * 2.5 + 9.,
            ));
            let p = middle + n * r * (0.92 + 0.16 * tuft) * Vec3::new(1., 0.92, 1.);
            let mut c = on(p, n, Slot::HeadTrim);
            c.cloth = Vec2::new(k as f32 / cols as f32 * 0.12, up * 0.03);
            c.open = 0.62 + 0.38 * tuft + 0.15 * n.y;
            (c.snow, c.loose) = (0.9, 0.6);
            out.push(c);
        }
    }
    let n = cols as u32 + 1;
    for i in 0..rows as u32 {
        for k in 0..n - 1 {
            let (a, b) = (base + i * n + k, base + (i + 1) * n + k);
            if i > 0 {
                out.tris.push([a, a + 1, b + 1]);
            }
            if i + 1 < rows as u32 {
                out.tris.push([a, b + 1, b]);
            }
        }
    }
}

fn cap(w: &Wearer, out: &mut Piece) {
    let (cols, runs, more): (usize, &[f32], usize) = match w.detail {
        Detail::Close => (36, &[0., 5., 20.], 6),
        Detail::Near => (30, &[0., 5., 22.], 4),
        Detail::Middle => (18, &[0.], 4),
        Detail::Far => (12, &[0.], 2),
    };
    // Six panels: how far it is to the nearest seam, with a sign that changes there.
    let near = |a: f32| {
        let t = a / (PI / 3.) + 0.5;
        let side = if t.round().rem_euclid(2.) < 1. {
            1.
        } else {
            -1.
        };
        (t - t.round()) * side * PI / 3.
    };
    crown(
        CAP,
        cols,
        runs,
        more,
        &|s: Place| {
            // The front panels are stiff and stand up.
            let tall = 9. * step(1.15, 0.4, s.a.abs()) * step(0.05, 0.5, s.t) * step(1., 0.62, s.t);
            let p = s.p + Vec3::new(0., 0.5, 1.) * tall;
            let mut c = on(p, s.n, Slot::Head);
            c.cloth = Vec2::new(s.a * 0.09, s.run * 0.001);
            c.seam = near(s.a) * 0.09;
            c.second = (0.90 - s.a.abs()) * 0.09;
            c.loose = 0.12;
            c.open = 0.8 + 0.2 * s.n.y;
            c
        },
        out,
    );
    let size = match w.detail {
        Detail::Close => [20, 6],
        Detail::Near => [16, 4],
        Detail::Middle => [8, 2],
        Detail::Far => [4, 1],
    };
    let bill = Peak {
        y: 127.,
        wide: 0.98,
        reach: 66.,
        lean: 0.18,
        bow: 9.,
        thick: 3.5,
    };
    bill.add(
        CAP,
        size,
        &|p, n, rim, at| {
            let mut c = on(p, n, Slot::Head);
            c.cloth = at * 0.001;
            c.second = 0.2;
            // Two rows of stitches along its rim.
            c.seam = (rim - 7.).abs().min((rim - 15.).abs()) * 0.001;
            c
        },
        out,
    );
    if w.detail.small() {
        let (p, n) = CLOTH.on(Vec3::Y);
        let ring = [(-2., 7.), (1.5, 7.), (3.5, 4.)].map(|(z, r)| (head::at(p + n * z), r * 0.001));
        out.cord(&ring, 8, |p, n, _| on_head(p, n, Slot::HeadTrim));
    }
}

/// The outside of a raised hood: over the head and down to the shoulders.
fn hood_away(p: Vec3) -> f32 {
    // A stiffened brim projects over the goggles. Ease it back into the
    // side panels by the temples, above the strap.
    let brim = step(1.760, 1.806, p.y) * step(0.014, 0.096, p.z);
    let q = Vec3::new(
        p.x * (1. + 0.16 * step(-0.02, 0.10, p.z)),
        p.y,
        p.z - 0.019 * brim,
    );
    let mut d = egg(
        q,
        Vec3::new(0., 1.746, -0.010),
        Vec3::new(0.1030, 0.124, 0.1350),
    );
    let neck = limb(
        p,
        Vec3::new(0., 1.672, -0.024),
        Vec3::new(0., 1.565, -0.022),
        0.078,
        0.100,
    );
    d = blend(d, neck, 0.05);
    // It rises to a soft point behind, and falls in folds from there to the neck.
    let point = egg(
        p,
        Vec3::new(0., 1.800, -0.095),
        Vec3::new(0.055, 0.060, 0.060),
    );
    d = blend(d, point, 0.08);
    let a = p.x.atan2(-p.z - 0.02);
    // Gathered fabric lies in curved folds between the goggle strap and
    // the shoulder seam. Keep the back continuous across the centre panel.
    let gathered = step(1.73, 1.67, p.y) * step(1.56, 1.62, p.y) * step(0.065, -0.035, p.z);
    let slack = (p.y - 1.621) * 89.
        + 2.4 * (1.6 * a).cos()
        + 0.45 * a.sin()
        + 0.8 * noise(Vec2::new(a * 1.7 + 5., p.y * 14.));
    d - gathered * (0.003 + 0.0045 * slack.sin())
}

/// How far a place is before the opening of a hood: an arch over the forehead, whose sides
/// come down along the cheeks and end on the collar, a hand apart.
fn opening(p: Vec3) -> f32 {
    let high = p.z
        - curve(
            &[
                (1.680, 0.066),
                (1.740, 0.064),
                (1.780, 0.099),
                (1.809, 0.132),
            ],
            p.y,
        );
    let around = p.x.abs().atan2(p.z + 0.02);
    let half = curve(
        &[(1.560, 0.10), (1.620, 0.28), (1.665, 0.53), (1.705, 0.72)],
        p.y,
    );
    let low = (half - around) * p.x.hypot(p.z + 0.02);
    mix(high, low, step(1.725, 1.685, p.y))
}

/// The hood of the jacket, up. It is sewn on at the foot of the collar and goes around it.
fn hood(w: &Wearer) -> Piece {
    let mut out = Piece::default();
    if w.style(Part::Headwear) != HOOD {
        return out;
    }
    let form = w.form;
    let (gap, target, hem) = match w.detail {
        Detail::Close => (0.0130, 1300, 6),
        Detail::Near => (0.0155, 820, 5),
        Detail::Middle => (0.024, 420, 3),
        Detail::Far => (0.040, 170, 0),
    };
    let x = lines(-0.150, 0.150, |_| gap);
    let y = lines(1.530, 1.900, |_| gap);
    let z = lines(-0.190, 0.150, |_| gap);
    let coat = w.coat();
    let field = |p: Vec3| {
        let d = hood_away(p);
        if p.y > 1.70 {
            return d;
        }
        // Over the collar, and into the jacket along its seam.
        let over = mix(-0.008, 0.008, step(1.545, 1.580, p.y)) - 0.05 * step(1.63, 1.69, p.y);
        // Smooth over the tubes of a quilt, which are too narrow for it.
        let round = [-0.0135, -0.0045, 0.0045, 0.0135];
        let under = round.map(|up| coat.away(p + Vec3::Y * up));
        blend(d, under.iter().sum::<f32>() / 4. - over, 0.02)
    };
    let mut skin = Skin::net([&x, &y, &z], &field);
    // Its foot ends in the jacket.
    let sunk = |p: Vec3| {
        if p.y > 1.63 {
            -0.05
        } else {
            mix(-coat.away(p) - 0.004, -0.05, step(1.560, 1.585, p.y))
        }
    };
    let past = |p: Vec3| opening(p).max(sunk(p)).max(1.540 - p.y);
    skin.cut(&field, &past);
    skin.thin(target, |_| 1.);
    skin.rest(&field);
    let corner = |p: Vec3, n: Vec3| {
        let low = step(1.660, 1.585, p.y);
        let mut c = Corner::new(p, n, Slot::Hood, HEAD.mix(form.trunk_hold(p), low));
        // As large as the head above and as the jacket below.
        c.p = form
            .sized_head(p)
            .lerp(form.sized(p), step(1.655, 1.590, p.y));
        c.cloth = Vec2::new(p.x + p.z * 0.4, p.y);
        // Three panels, the middle one narrower at the neck.
        let panel = mix(0.028, 0.044, step(1.64, 1.74, p.y));
        c.seam = p.x.abs() - panel + 0.008 * step(-0.05, 0.115, p.z);
        // Carry the jacket yoke up under the chin and round the nape.
        // A bound edge separates the outer shell from the face opening.
        let collar = 1.633 + 0.22 * p.z + 0.015 * (p.x * 28.).cos();
        c.second = collar - p.y;
        c.trim = opening(p) + 0.009;
        c.loose = 0.45 * step(0.01, 0.05, -opening(p));
        c.open = (0.35 + 0.65 * (field(p + n * 0.02) / 0.02).clamp(0., 1.))
            * mix(0.6, 1., step(1.555, 1.60, p.y));
        c.snow = 0.8;
        c
    };
    out = Piece::from_skin(&skin, |_| 0, &[10.], |p, n, _| corner(p, n));
    // The lining, which one sees beside the face.
    const THICK: f32 = 0.007;
    let mut inner = Skin {
        p: skin.p.clone(),
        n: skin.n.clone(),
        tris: skin.tris.iter().map(|t| [t[0], t[2], t[1]]).collect(),
    };
    inner.thin(target / 3, |_| 1.);
    let lined = |p: Vec3, n: Vec3| {
        let mut c = corner(p - n * THICK, -n);
        c.slot = Slot::Lining;
        (c.open, c.snow, c.seam) = (0.42, 0., 0.2);
        c
    };
    out.add(Piece::from_skin(
        &inner,
        |_| 0,
        &[10.],
        |p, n, _| lined(p, n),
    ));
    out.rim(&skin, &past, [THICK, 0.03], |p, n, inside| {
        let mut c = corner(p, n);
        if inside {
            let (p, n) = settle(&|p| field(p) + THICK, p, 0.05);
            c = lined(p + n * THICK, n);
        }
        c.seam = 0.2;
        c
    });
    if hem > 0 {
        // A cord runs in the hem and rounds it.
        for mut ring in skin.loops() {
            // All but the foot, which is the longest part beside the line of the opening.
            let on = |i: &u32| opening(skin.p[*i as usize]).abs() < 0.004;
            let off = |k: usize| {
                (ring[k..]
                    .iter()
                    .chain(&ring[..k])
                    .rev()
                    .take_while(|i| !on(i)))
                .count()
            };
            let Some(first) = (0..ring.len())
                .filter(|&k| on(&ring[k]))
                .max_by_key(|&k| off(k))
            else {
                continue;
            };
            ring.rotate_left(first);
            let mut line: Vec<Vec3> = (ring.iter().filter(|i| on(i)))
                .map(|&i| skin.p[i as usize] - skin.n[i as usize] * 0.003)
                .collect();
            if line.len() < 8 {
                continue;
            }
            let last = line.len() - 1;
            for _ in 0..10 {
                let old = line.clone();
                for i in 1..last {
                    line[i] = old[i] * 0.5 + (old[i - 1] + old[i + 1]) * 0.25;
                }
            }
            let line = path(&line, if w.detail == Detail::Close { 34 } else { 20 });
            let line: Vec<_> = line.into_iter().map(|p| (p, 0.0052)).collect();
            out.cord(&line, hem, |p, n, at| {
                let mut c = corner(p, n);
                (c.cloth, c.trim, c.seam, c.open) = (at, 0.02, 0.2, 0.9);
                c
            });
        }
    }
    out
}
