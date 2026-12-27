//! Hair: a cap over the skull with a border that follows the hairline, locks
//! that lie on it, and a tail that hangs from the bones of the hair.

use super::body::{Form, Hold};
use super::cage::Cage;
use super::field::{blend, hash, limb, mix, noise3, step};
use super::hats::{self, HEAD};
use super::head::{self, COLS};
use super::material::{Material, Slot, Weave};
use super::net::{Skin, lines, slope};
use super::sew::{Corner, Piece, path};
use super::{Detail, Kind, Style, Wearer};
use crate::character::look::{Look, Part};
use crate::character::skeleton::Bone;
use glam::{Vec2, Vec3};
use std::f32::consts::TAU;

const SHORT: u8 = 0;
const SHAVED: u8 = 1;
const PONYTAIL: u8 = 4;

pub const KIND: Kind = Kind {
    styles: &[
        Style {
            name: "Short",
            like: SHORT,
        },
        Style {
            name: "Shaved",
            like: SHAVED,
        },
        Style {
            name: "Bob",
            like: PONYTAIL,
        },
        Style {
            name: "Long",
            like: PONYTAIL,
        },
        Style {
            name: "Ponytail",
            like: PONYTAIL,
        },
        Style {
            name: "Braids",
            like: PONYTAIL,
        },
        Style {
            name: "Curls",
            like: SHORT,
        },
        Style {
            name: "Locs",
            like: PONYTAIL,
        },
        Style {
            name: "None",
            like: SHAVED,
        },
    ],
    pieces: &[
        (&[Part::Hair, Part::Headwear, Part::Face], cap),
        (&[Part::Hair, Part::Headwear, Part::Face], more),
    ],
    paint,
};

fn paint(look: &Look, _: &Form) -> Vec<(Slot, Material)> {
    let [main, ends, _] = look.part(Part::Hair).dyes.map(|d| d.linear());
    vec![(
        Slot::Hair,
        Material::new([main, ends, main], Weave::Hair).gloss(0.25),
    )]
}

/// Rows of the cap from the hairline up, before it closes over the top.
const ROWS: usize = 6;

/// Height of the hairline by column from the middle of the forehead to the nape, mm.
const LINE: [f32; 13] = [
    148., 149., 150., 147., 140., 126., 112., 62., 99., 90., 16., 2., -2.,
];

/// How the hair lies on the head, mm.
#[derive(Clone, Copy)]
struct Cut {
    /// Where it begins and lies flat: the crown, or the band of a ponytail.
    from: Vec3,
    /// How thick it is at the hairline and higher up.
    line: f32,
    side: f32,
    top: f32,
    /// How much lower the border is than the hairline.
    low: f32,
    /// Depth of the ridges along the threads.
    deep: f32,
}

const CROWN: Vec3 = Vec3::new(8., 186., -34.);
const TIE: Vec3 = Vec3::new(0., 104., -108.);

/// The cap, smoothed `rounds` times and combed. Face `r * COLS + k` of the first
/// cage lies in row `r` and column `k`.
fn combed(form: &Form, cut: Cut, rounds: usize) -> Cage {
    let mut cage = Cage::default();
    let hold = |p: Vec3, thick: f32, open: f32| {
        let mut c = Corner::new(head::at(p), Vec3::Y, Slot::Hair, HEAD);
        (c.loose, c.open, c.snow) = (thick, open, 0.4);
        c
    };
    let middle = Vec3::new(0., 92., 0.);
    let mut rows: Vec<Vec<u32>> = vec![];
    for r in 0..=ROWS {
        let v = ((r as f32 - 0.92) / (ROWS as f32 - 0.92)).max(0.);
        let ids = (0..COLS).map(|k| {
            let c = k.min(COLS - k);
            let high = step(95., 165., mix(LINE[c], 170.5, v));
            let thick = if r == 0 {
                -2.5
            } else {
                mix(cut.line, mix(cut.side, cut.top, high), step(0., 0.45, v))
            };
            // The line wanders a little.
            let line = LINE[c]
                - cut.low * step(70., 30., (c as f32 - 8.).abs() * 20. + 20.).max(0.4)
                + 3. * (noise3(Vec3::new(k as f32 * 1.3, 4., 0.)) - 0.5);
            let p = head::place(form, k, mix(line, 170.5, v));
            let out = (p - middle) * Vec3::new(1., 0.9, 1.);
            let p = p + out.normalize() * thick;
            cage.push(hold(p, step(0., 0.3, v), if r < 2 { 0.75 } else { 1. }))
        });
        rows.push(ids.collect());
    }
    // Over the top, to a small ring.
    for q in [0.70f32, 0.38, 0.14] {
        let ids = (0..COLS).map(|k| {
            let p = head::place(form, k, 171.);
            let skull = Vec3::new(p.x * q, 170.5 + 19.5 * (1. - q * q), p.z * q);
            let out = Vec3::new(skull.x, 70., skull.z).normalize();
            cage.push(hold(skull + out * cut.top, 1., 1.))
        });
        rows.push(ids.collect());
    }
    for pair in rows.windows(2) {
        cage.band(&pair[0], &pair[1]);
    }
    cage.close(&rows[rows.len() - 1]);
    cage.fit();
    for _ in 0..rounds {
        cage = cage.smoothed();
    }
    cage.face_out();
    for c in &mut cage.points {
        // Threads run away from where the hair begins: around the head from the
        // crown, over it from the band.
        let to = (c.p - head::at(cut.from)) * 1000.;
        let a = to.x.atan2(if cut.from.z < -80. { to.y } else { to.z });
        let along = to.length() * 0.001;
        c.cloth = Vec2::new(a * 0.09, along);
        let turn = Vec3::new(a.cos() * 3.1, a.sin() * 3.1, along * 11.);
        let broad = 1. - (2. * noise3(turn) - 1.).abs();
        let small = noise3(Vec3::new(a.cos() * 8., a.sin() * 8., along * 17.)) - 0.5;
        let by = (broad - 0.55) * cut.deep + small * cut.deep * 0.55;
        c.p += c.n * (by * c.loose * 0.001);
        c.open *= mix(0.72, 1., broad);
        c.loose = 0.;
    }
    cage
}

fn cap(w: &Wearer) -> Piece {
    if hats::worn(w) {
        return Piece::default();
    }
    let cut = match w.style(Part::Hair) {
        SHAVED => Cut {
            from: CROWN,
            line: 1.6,
            side: 4.2,
            top: 5.5,
            low: 0.,
            deep: 0.,
        },
        PONYTAIL => Cut {
            from: TIE,
            line: 2.4,
            side: 5.,
            top: 7.5,
            low: -1.,
            deep: 2.4,
        },
        _ => Cut {
            from: CROWN,
            line: 3.5,
            side: 7.,
            top: 11.,
            low: 0.,
            deep: 4.2,
        },
    };
    let (rounds, target) = match w.detail {
        Detail::Close => (2, 2400),
        Detail::Near => (2, 1300),
        Detail::Middle => (1, 600),
        Detail::Far => (1, 150),
    };
    let mut out = combed(w.form, cut, rounds).piece();
    out.thin(target, |_| 1.);
    out.wrap(TAU * 0.09);
    out.sized_head(w.form)
}

/// What lies on the cap or hangs from it.
fn more(w: &Wearer) -> Piece {
    let mut out = Piece::default();
    if hats::worn(w) {
        return out;
    }
    match w.style(Part::Hair) {
        SHORT if w.detail.small() => locks(w, &mut out),
        PONYTAIL => tail(w.detail, head::at(TIE), &mut out),
        _ => {}
    }
    out.sized_head(w.form)
}

/// Tapered locks on short hair, swept to one side in front.
fn locks(w: &Wearer, out: &mut Piece) {
    let parts = if w.detail == Detail::Close { 6 } else { 4 };
    // They lie on a cap that reaches a little lower.
    let under = Cut {
        from: CROWN,
        line: 3.0,
        side: 7.6,
        top: 12.0,
        low: 13.,
        deep: 2.5,
    };
    let mut on = combed(w.form, under, 2);
    on.face_out();
    // Short ones at the sides and behind, then long ones from the crown over them.
    for (many, from, to, sweep) in [
        (26, 5.2, 0.2, 0.25),
        (20, 7.0, 1.6, 0.6),
        (22, 8.6, 3.0, 1.0),
    ] {
        for i in 0..many {
            let own = |s: f32| noise3(Vec3::new(i as f32 * 2.3 + 0.5, s, 7. + from));
            let col = (i as f32 + 0.8 * own(4.)) * COLS as f32 / many as f32;
            let front = step(6.5, 3., col.min(COLS as f32 - col));
            let sweep = 1.6 * sweep * (own(1.) - 0.5) + front * (0.7 + 0.8 * own(6.));
            let top = from - 1.3 * own(2.);
            let end = mix(to, 0.1, front * step(1., 3., to)) + 1.4 * own(3.) * own(3.);
            let half = 0.0074 * mix(0.75, 1.25, own(5.));
            let line: Vec<(Vec3, Vec3, f32)> = (0..=parts)
                .map(|i| {
                    let t = i as f32 / parts as f32;
                    let row = mix(top, end, t);
                    let col = (col - sweep * (t * t - 0.4)).rem_euclid(COLS as f32);
                    let (r, k) = (row as usize, (col as usize).min(COLS - 1));
                    let (p, n) = on.place(r * COLS + k, col - k as f32, row - r as f32, 2);
                    let taper = step(0., 0.25, t) * step(1.02, 0.45, t);
                    (p + n * 0.0008, n, half * taper + 0.0012)
                })
                .collect();
            let tint = own(8.);
            out.lock(&line, 0.24 + 0.2 * own(9.), |p, n, at| {
                let mut c = Corner::new(p, n, Slot::Hair, HEAD);
                c.cloth = Vec2::new(at.x + tint, at.y + 0.05);
                c.open = 0.8 + 0.2 * tint;
                c
            });
        }
    }
}

/// A ponytail that leaves the head a little upward and falls of its own weight.
fn tail(detail: Detail, tie: Vec3, out: &mut Piece) {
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
    if detail.small() {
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
            out.lock(&line, 0.3, |p, n, at| {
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
