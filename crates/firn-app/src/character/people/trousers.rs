//! Trousers: one field for the seat and both legs, so that the crotch is cloth
//! and not two pipes. The knees are cut bent, the cloth stacks over the boots, and
//! each leg creases in its own way. A [`Cut`] says how wide one is and what is
//! sewn on.

use super::body::{Form, SIDES};
use super::coat::{self, FOLDS, seams};
use super::field::{Fold, Tube, between, blend, bump, curve, hash, mix, step};
use super::material::{Material, Slot, Weave};
use super::net::{Skin, lines};
use super::sew::{Corner, Piece, path};
use super::{Detail, Kind, Style, Wearer, pack};
use crate::character::look::{Look, Part};
use glam::{Vec2, Vec3};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

const BIB: u8 = 3;

pub const KIND: Kind = Kind {
    styles: &[
        Style {
            name: "Shell",
            like: 0,
        },
        Style {
            name: "Baggy",
            like: 1,
        },
        Style {
            name: "Slim",
            like: 2,
        },
        Style {
            name: "Bib",
            like: BIB,
        },
    ],
    pieces: &[
        (&[Part::Trousers], |w| Trousers::new(w).make(w)),
        // The coat and all it depends on.
        (
            &[Part::Trousers, Part::Jacket, Part::Pack, Part::Gloves],
            bib,
        ),
    ],
    paint,
};

struct Cut {
    /// Room at the thigh, the knee and the hem against a shell, m.
    room: [f32; 3],
    /// Depth of the folds against those of a shell.
    folds: f32,
    /// How much lower the cloth lies on the boot, m.
    long: f32,
    /// Pockets on the thighs in place of a vent.
    cargo: bool,
    piping: f32,
    /// Metres into the second colour, and from a line in the third.
    panels: fn(&Place) -> (f32, f32),
}

/// A place on a leg, for its panels.
struct Place {
    y: f32,
    /// Metres round the leg from its front and from its outer side.
    front: f32,
    outer: f32,
    /// Radians from its inner side.
    inner: f32,
}

impl Place {
    /// A guard at the lower end, only on the inside where the edges of the skis rub.
    /// All the way round it would look like the shaft of the boot, and the trousers
    /// too short.
    fn scuff(&self, high: f32) -> f32 {
        mix(0.09, high, step(1.45, 0.75, self.inner)) - self.y
    }
}

const SHELL: Cut = Cut {
    room: [0.; 3],
    folds: 1.,
    long: 0.,
    cargo: false,
    piping: 0.,
    // The knee and the lower end are of a tougher cloth.
    panels: |s| {
        let knee = Vec2::new(s.front, (s.y - 0.575) * 0.62).length();
        ((0.075 - knee).max(s.scuff(0.300)), 0.2)
    },
};

const BAGGY: Cut = Cut {
    room: [0.010, 0.017, 0.013],
    folds: 1.35,
    long: 0.012,
    cargo: true,
    piping: 0.,
    panels: |s| (s.scuff(0.270), 0.2),
};

const SLIM: Cut = Cut {
    room: [-0.008, -0.012, -0.005],
    folds: 0.7,
    long: -0.010,
    cargo: false,
    piping: 0.0035,
    // A panel down the outside with a line before and behind it.
    panels: |s| {
        let into = 0.030 - s.outer.abs();
        (into, into + 0.009)
    },
};

const BIBS: Cut = Cut {
    room: [0.004, 0.006, 0.005],
    folds: 1.1,
    long: 0.004,
    cargo: false,
    piping: 0.0028,
    // Two lines, with the zip between them.
    panels: |s| (s.scuff(0.320), 0.034 - s.outer.abs()),
};

const CUTS: [&Cut; 4] = [&SHELL, &BAGGY, &SLIM, &BIBS];

fn cut(style: u8) -> &'static Cut {
    CUTS[usize::from(style).min(CUTS.len() - 1)]
}

fn paint(look: &Look, form: &Form) -> Vec<(Slot, Material)> {
    let choice = look.part(Part::Trousers);
    let shell = Material::of(choice, Weave::Shell).cloth();
    let shell = shell.folds(FOLDS).gloss(0.09);
    let shell = shell.piping(cut(choice.style).piping);
    vec![(Slot::Trousers, shell.fit(form.up(0.145), form.up(0.985)))]
}

/// Whether a bib is worn over the jacket.
pub fn bib_over(look: &Look) -> bool {
    look.part(Part::Trousers).style == BIB && look.part(Part::Jacket).style == coat::FLEECE
}

/// The outside of the coat, or of the bib where that lies over it.
pub fn outside(w: &Wearer, p: Vec3) -> f32 {
    let coat = w.coat().away(p);
    if bibbed(w) {
        coat.min((coat - BIB_OUT - 0.002).max(bib_beyond(p)))
    } else {
        coat
    }
}

fn bibbed(w: &Wearer) -> bool {
    w.style(Part::Trousers) == BIB && w.style(Part::Jacket) == coat::FLEECE
}

/// How far the bib lies over the fleece, m.
const BIB_OUT: f32 = 0.012;

/// Above the bib, or below where it goes on in the trousers.
fn bib_beyond(p: Vec3) -> f32 {
    let ahead = (p.z + 0.022) / p.x.hypot(p.z + 0.022).max(1e-3);
    let high = if ahead > 0. { 1.355 } else { 1.300 };
    let top = mix(1.215, high, step(0.30, 0.86, ahead.abs()));
    (p.y - top).max(0.835 - p.y)
}

const TOP: f32 = 1.12;
/// Where the trousers end under the jacket.
const WAIST: f32 = 1.055;
const LOW: f32 = 0.77;

pub struct Trousers {
    cut: &'static Cut,
    seat: Tube,
    leg: [Tube; 2],
}

fn odd(seed: u32, k: u32) -> f32 {
    hash(seed.wrapping_mul(173) + k + 9) * 2. - 1.
}

impl Trousers {
    pub fn new(w: &Wearer) -> Self {
        let cut = cut(w.style(Part::Trousers));
        Self {
            cut,
            seat: seat(w.form, cut),
            leg: [0, 1].map(|side| leg(w.form, side, cut)),
        }
    }

    /// The outside, filled, tucked in where the coat covers it and well inside of
    /// it in the crease of the hip.
    fn away(&self, p: Vec3) -> f32 {
        self.cloth(p) + 0.022 * step(0.872, 0.925, p.y) + 0.026 * step(0.955, 1.03, p.y)
    }

    fn cloth(&self, p: Vec3) -> f32 {
        let near = usize::from(p.x < 0.);
        let mut d = self.leg[near].away(p);
        if p.y > 0.72 {
            if p.x.abs() < 0.07 {
                d = blend(d, self.leg[1 - near].away(p), 0.022);
            }
            d = blend(d, self.seat.away(p), 0.045);
        }
        d
    }

    fn beyond(&self, p: Vec3) -> f32 {
        let a = p.x.abs() - 0.145;
        let cuff = 0.150 - self.cut.long
            + 0.020 * step(-0.02, 0.06, p.z)
            + 0.006 * (a * 40. + p.x * 11.).sin();
        (p.y - WAIST).max(cuff - p.y)
    }

    pub fn skin(&self, detail: Detail) -> Skin {
        let (gap, target) = match detail {
            Detail::Close => (0.0165, 4350),
            Detail::Near => (0.0185, 2950),
            Detail::Middle => (0.028, 2000),
            Detail::Far => (0.045, 650),
        };
        // Closer lines in the fork, where the cloth stacks and behind the knees.
        let x = lines(-0.30, 0.30, |x| gap * mix(1., 0.55, bump(x / 0.07)));
        let y = lines(0.12, WAIST + 0.03, |y| {
            let knee = bump((y - 0.60) / 0.12);
            let fork = bump((y - 0.80) / 0.10);
            gap * mix(1.05, 0.72, step(0.46, 0.38, y).max(knee).max(fork))
        });
        let z = lines(-0.225, 0.185, |_| gap);
        let away = |p: Vec3| self.away(p);
        let mut skin = Skin::net([&x, &y, &z], &away);
        skin.cut(&away, &|p| self.beyond(p));
        // The coat covers the seat, but the crease of the hip bends it.
        // Below it the seat turns under in a tuck, and shows its edge from behind.
        skin.thin(target, |p| {
            let crease = step(-0.06, 0.02, p.z);
            let under = 2.5 * bump((p.y - 0.83) / 0.09) * step(0.04, -0.04, p.z);
            mix(1. + under, mix(0.15, 0.9, crease), step(0.90, 0.94, p.y))
        });
        skin.rest(&away);
        skin.soften_by(&away, 0.5, 0.014);
        skin
    }

    fn make(&self, w: &Wearer) -> Piece {
        let (form, skin) = (w.form, self.skin(w.detail));
        let beyond = |p: Vec3| self.beyond(p);
        let round = [self.leg[0].girth * TAU, self.leg[1].girth * TAU];
        let corner = |p: Vec3, n: Vec3, chart: usize| self.corner(form, p, n, chart);
        let mut out = Piece::from_skin(&skin, |p| usize::from(p.x < 0.), &round, corner);
        out.rim(&skin, &beyond, [0.006, 0.05], |p, n, lining| {
            let mut c = self.corner(form, p, n, usize::from(p.x < 0.));
            if lining {
                c.slot = Slot::Lining;
                c.open = 0.35;
            }
            (c.seam, c.loose) = (0.2, 0.1);
            c
        });
        if w.detail.small() {
            self.fittings(form, &mut out);
        }
        out.sized(form)
    }

    /// Vents and pockets.
    fn fittings(&self, form: &Form, out: &mut Piece) {
        let away = |p: Vec3| self.away(p);
        for (side, s) in SIDES.into_iter().enumerate() {
            let at = |deg: f32, y: f32| {
                let along = (form.hip[side].y - y) / (form.hip[side].y - form.ankle[side].y);
                self.leg[side].point(along * self.leg[side].length, deg.to_radians())
            };
            // A strip that goes round the leg, from the front to the back.
            let mut patch = |[from, to]: [f32; 2], y: f32, half: f32, lift: f32, seam: f32| {
                let round: Vec<Vec3> = (0..9)
                    .map(|i| at(mix(from, to, i as f32 / 8.), y))
                    .collect();
                out.band(
                    &away,
                    &round,
                    |_| half,
                    lift,
                    false,
                    |p, n, q| {
                        let mut c = self.corner(form, p, n, side);
                        c.cloth = Vec2::new(q.y + 0.5 * s, p.y);
                        c.seam = (p.y - y) + seam;
                        (c.second, c.trim, c.loose) = (-0.2, 0.2, 0.1);
                        c
                    },
                );
            };
            if self.cut.cargo {
                patch([58., 122.], 0.676, 0.066, 0.011, 0.2);
                patch([55., 125.], 0.735, 0.021, 0.016, 0.014);
                continue;
            }
            // A pocket under a flap.
            patch([28., 76.], 0.792, 0.026, 0.0045, 0.018);
            // A zip at the outside of the thigh lets air in.
            let vent = path(&[at(96., 0.745), at(94., 0.67), at(93., 0.595)], 7);
            out.band(
                &away,
                &vent,
                |_| 0.0045,
                0.0040,
                false,
                |p, n, _| {
                    let mut c = self.corner(form, p, n, side);
                    c.slot = Slot::Zip;
                    (c.seam, c.second, c.trim, c.loose) = (0.2, -0.2, 0.2, 0.);
                    c
                },
            );
        }
    }

    fn corner(&self, form: &Form, p: Vec3, n: Vec3, chart: usize) -> Corner {
        let mut c = Corner::new(p, n, Slot::Trousers, form.leg_hold(p));
        let s = self.leg[chart].spot(p);
        c.cloth = Vec2::new(s.angle * self.leg[chart].girth, p.y);
        let h = 0.035;
        let own = ((self.away(p + n * h) / h) * 1.15 - 0.10).clamp(0., 1.);
        c.open = form.open(p, n) * mix(0.35, 1., own);
        if p.y > 0.87 {
            // In the shade of the coat.
            c.open *= mix(1., 0.45, step(0.87, 0.93, p.y));
        }
        c.snow = 0.8;
        let round = |from: f32| between(s.angle, from) * self.leg[chart].girth;
        (c.second, c.trim) = (self.cut.panels)(&Place {
            y: p.y,
            front: round(0.05),
            outer: round(FRAC_PI_2),
            inner: between(s.angle, -FRAC_PI_2).abs(),
        });
        // A seam runs down the middle of the seat and round the panels.
        c.seam = seams(&[-c.second, p.x]);
        c.loose = 0.5 + 0.3 * step(0.40, 0.25, p.y);
        c
    }
}

/// The seat: two rounds with a hollow between them, under which the cloth goes on
/// to the legs. It ends at the crotch.
fn seat(form: &Form, cut: &Cut) -> Tube {
    const ROWS: usize = 28;
    let rows: Vec<_> = (0..ROWS)
        .map(|r| {
            let y = mix(TOP, LOW, r as f32 / (ROWS - 1) as f32);
            let ease = mix(0.014, 0.009, step(0.90, 0.99, y)) + 0.5 * cut.room[0];
            let mut s = form.trunk(y.max(0.90)).grown(ease);
            s.side *= curve(&[(0.77, 0.40), (0.81, 0.72), (0.86, 0.95), (0.91, 1.)], y);
            s.front *= curve(&[(0.77, 0.30), (0.81, 0.72), (0.86, 0.93), (0.91, 1.)], y);
            s.back *= curve(&[(0.77, 0.25), (0.80, 0.55), (0.84, 0.82), (0.89, 1.)], y);
            s
        })
        .collect();
    let mut tube = Tube::new(
        [Vec3::new(0., TOP, -0.026), Vec3::new(0., LOW, -0.026)],
        [Vec3::Z, Vec3::X],
        ROWS,
        |_| Vec2::ZERO,
        |a, angle| {
            let r = (a / (TOP - LOW) * (ROWS - 1) as f32).round() as usize;
            let y = TOP - a;
            let behind = between(angle, PI);
            let split = 0.016 * bump(behind / 0.42) * bump((y - 0.865) / 0.11);
            let round = 0.008 * bump((behind.abs() - 0.62) / 0.55) * bump((y - 0.895) / 0.10);
            rows[r.min(ROWS - 1)].radius(angle) - split + round
        },
    );
    for (k, s) in SIDES.into_iter().enumerate() {
        // In front the cloth is drawn from the crotch up to the hips.
        for i in 0..2u32 {
            let j = odd(k as u32 + 40, i);
            tube.fold(
                &Fold {
                    from: (s * (7. + 4. * j), TOP - 0.830),
                    to: (
                        s * (52. + 18. * i as f32 + 6. * j),
                        TOP - 0.850 - 0.034 * i as f32,
                    ),
                    bow: -s * 0.012,
                    wide: (0.014, 0.026),
                    high: (0.010, 0.010),
                },
                300 + 10 * k as u32 + i,
            );
        }
    }
    tube
}

/// Half widths of a leg at a height, from its middle line to the outside, the
/// inside, the front and the back. High up the insides of both meet, and part
/// further down like an upturned V.
#[rustfmt::skip]
const LEG: [(f32, [f32; 4]); 12] = [
    (0.14, [0.093, 0.090, 0.121, 0.116]),
    (0.19, [0.092, 0.089, 0.112, 0.115]),
    (0.24, [0.091, 0.087, 0.104, 0.112]),
    (0.31, [0.089, 0.084, 0.097, 0.109]),
    (0.42, [0.086, 0.081, 0.090, 0.108]),
    (0.52, [0.081, 0.081, 0.093, 0.099]),
    (0.60, [0.082, 0.088, 0.104, 0.091]),
    (0.68, [0.086, 0.103, 0.110, 0.101]),
    (0.75, [0.089, 0.1135, 0.112, 0.109]),
    (0.81, [0.091, 0.119, 0.112, 0.115]),
    (0.88, [0.088, 0.116, 0.102, 0.119]),
    (1.04, [0.060, 0.080, 0.075, 0.095]),
];

fn leg(form: &Form, side: usize, cut: &Cut) -> Tube {
    let s = SIDES[side];
    let (from, to) = (form.hip[side], form.ankle[side]);
    let high = from.y - to.y;
    let long = (to - from).length();
    let thick = mix(1., form.limb, 0.8);
    let hips = mix(0., 0.006, form.woman);
    let mut tube = Tube::new(
        [from, to],
        [Vec3::Z, Vec3::X * s],
        72,
        |_| Vec2::ZERO,
        |a, angle| {
            let y = from.y - a / long * high;
            let half = |k: usize| {
                let line: [(f32, f32); 12] = std::array::from_fn(|i| (LEG[i].0, LEG[i].1[k]));
                curve(&line, y)
            };
            let (si, co) = angle.sin_cos();
            let wide = if si > 0. {
                half(0) + hips * step(0.7, 0.9, y)
            } else {
                half(1)
            };
            let deep = if co > 0. { half(2) } else { half(3) };
            let full = 2.15;
            let r = ((si / wide).abs().powf(full) + (co / deep).abs().powf(full)).powf(-1. / full);
            // Inside there is less room to be wide.
            let [thigh, knee, hem] = cut.room;
            let room = curve(&[(0.2, hem), (0.55, knee), (0.80, thigh), (1.0, 0.)], y);
            // At the fork the thighs are full, however slim the leg: the gap between
            // them closes to a point and is no square arch.
            let fork = step(0.56, 0.74, y) * step(0.90, 0.82, y) * (-si).max(0.);
            let own = r * mix(1., thick, step(0.2, 0.45, y)) + room * mix(1., 0.4, (-si).max(0.));
            mix(own, own.max(r + room.max(0.)) + 0.009, fork)
        },
    )
    .domed();
    tube.slack(0.006, 0.15, 5. + 11. * side as f32);
    let mut seed = 400 + 100 * side as u32;
    let base = seed;
    let long_at = |y: f32| (from.y - y) / high * long;
    // Angles go from the front to the outside, heights are those of the skier.
    let mut press =
        |from: (f32, f32), to: (f32, f32), bow: f32, wide: (f32, f32), high: (f32, f32)| {
            seed += 1;
            tube.fold(
                &Fold {
                    from: (from.0, long_at(from.1)),
                    to: (to.0, long_at(to.1)),
                    bow,
                    wide,
                    high,
                }
                .by(cut.folds),
                seed,
            );
        };
    let j = |k: u32| odd(base, k);
    // Behind, everything hangs from the seat and is held at the crotch: one
    // smile under the round of the seat, and slants from the crotch across the
    // back of the thigh to the outside of the knee.
    press(
        (262. + 5. * j(1), 0.800),
        (138. + 8. * j(2), 0.842 + 0.006 * j(3)),
        -0.022,
        (0.018, 0.026),
        (0.013, 0.013),
    );
    for k in 0..2u32 {
        let k_ = k as f32;
        press(
            (256. - 8. * k_ + 5. * j(k + 4), 0.785 - 0.030 * k_),
            (140. - 16. * k_ + 9. * j(k + 6), 0.752 - 0.082 * k_),
            -0.016,
            (0.017, 0.031),
            (0.013, 0.014),
        );
    }
    // In front from the crotch down across the thigh.
    for k in 0..3u32 {
        let k_ = k as f32;
        press(
            (-66. + 6. * j(k + 8), 0.812 - 0.014 * k_),
            (14. + 27. * k_ + 8. * j(k + 11), 0.780 - 0.076 * k_),
            0.014 * j(k + 14),
            (0.016, 0.033),
            (0.013, 0.015),
        );
    }
    // A long fall down the outside, from the hip to the knee.
    press(
        (92. + 10. * j(17), 0.83),
        (62. + 10. * j(18), 0.625),
        0.012 * j(19),
        (0.022, 0.028),
        (0.010, 0.012),
    );
    // Pushed together in the hollow of the knee, and drawn round it to the front.
    for k in 0..3u32 {
        let y = 0.640 - 0.043 * k as f32 + 0.007 * j(k + 40);
        press(
            (120. + 12. * j(k + 44), y + 0.018 * j(k + 48)),
            (243. + 12. * j(k + 52), y + 0.016 * j(k + 56)),
            -0.012 + 0.010 * j(k + 60),
            (0.017, 0.019),
            (0.015, 0.014),
        );
    }
    for k in 0..4u32 {
        let (way, up) = (
            if k & 1 == 0 { 1. } else { -1. },
            if k < 2 { 1. } else { -1. },
        );
        press(
            (way * (34. + 8. * j(k + 64)), 0.578 + 0.036 * up),
            (
                way * (112. + 12. * j(k + 68)),
                0.590 + up * (0.085 + 0.02 * j(k + 72)),
            ),
            way * up * 0.018,
            (0.016, 0.027),
            (0.011, 0.013),
        );
    }
    // A slant down the calf, from the back of the knee to the front of the boot.
    for k in 0..2u32 {
        let deg = 215. - 180. * k as f32 + 20. * j(k + 76);
        press(
            (deg, 0.500 + 0.015 * j(k + 80)),
            (deg - 80., 0.375 + 0.015 * j(k + 84)),
            0.014 * j(k + 88),
            (0.018, 0.026),
            (0.011, 0.012),
        );
    }
    // It stacks over the boot in a few broken rings that lean against each other.
    for k in 0..5u32 {
        let deg = 100. + 144. * k as f32 + 20. * j(k + 92);
        let y = 0.352 - 0.036 * k as f32;
        press(
            (deg, y + 0.012 * j(k + 101)),
            (
                deg + 175. + 25. * j(k + 110),
                y - 0.004 + 0.014 * j(k + 119),
            ),
            0.016 * j(k + 128),
            (0.017, 0.021),
            (0.015, 0.014),
        );
    }
    tube
}

/// The upper part of a bib and its braces, over the fleece. Any other jacket hides
/// them.
fn bib(w: &Wearer) -> Piece {
    if !bibbed(w) {
        return Piece::default();
    }
    let (form, coat, legs) = (w.form, w.coat(), Trousers::new(w));
    let (gap, target) = match w.detail {
        Detail::Close => (0.0165, 1900),
        Detail::Near => (0.0185, 1300),
        Detail::Middle => (0.028, 750),
        Detail::Far => (0.045, 200),
    };
    // It goes on where the trousers end, and swells over what is tucked in.
    let away = |p: Vec3| {
        let over = step(0.815, 0.912, p.y);
        mix(legs.cloth(p) - 0.0015, coat.away(p) - BIB_OUT, over)
    };
    let beyond = bib_beyond;
    let x = lines(-0.26, 0.26, |_| gap);
    let y = lines(0.82, 1.38, |_| gap);
    let z = lines(-0.235, 0.215, |_| gap);
    let mut skin = Skin::net([&x, &y, &z], &away);
    skin.cut(&away, &beyond);
    skin.thin(target, |_| 1.);
    skin.rest(&away);
    skin.soften(&away, gap * 0.45);
    let corner = |p: Vec3, n: Vec3| {
        let mut c = legs.corner(form, p, n, usize::from(p.x < 0.));
        c.open = form.open(p, n);
        if p.y > 1.0 {
            c.hold = coat::hold(form, p);
        }
        c.cloth = Vec2::new(p.x.atan2(p.z + 0.022) * 0.17, p.y);
        (c.second, c.trim, c.loose) = (-0.2, 0.2, 0.2);
        // Bound along the top, and sewn to the trousers at the waist.
        c.seam = seams(&[-beyond(p) - 0.014, p.y - 1.02]);
        c
    };
    let mut out = Piece::from_skin(&skin, |_| 0, &[0.17 * TAU], |p, n, _| corner(p, n));
    out.rim(&skin, &beyond, [0.004, 0.02], |p, n, _| {
        let mut c = corner(p, n);
        (c.seam, c.loose) = (0.2, 0.);
        c
    });
    if w.detail.small() {
        let pocket: Vec<Vec3> = (0..9)
            .map(|i| coat.front(0.075 * (i as f32 / 4. - 1.), 1.245) + Vec3::Z * 0.012)
            .collect();
        out.band(
            &away,
            &pocket,
            |_| 0.055,
            0.005,
            false,
            |p, n, _| {
                let mut c = corner(p, n);
                c.seam = p.y - 1.245 - 0.040;
                c
            },
        );
    }
    // The straps of a pack hide the braces.
    if !pack::worn(w) {
        for s in SIDES {
            let brace = path(
                &[
                    Vec3::new(0.078 * s, 1.325, 0.14),
                    Vec3::new(0.086 * s, 1.42, 0.10),
                    Vec3::new(0.100 * s, 1.52, 0.050),
                    Vec3::new(0.104 * s, 1.555, -0.025),
                    Vec3::new(0.090 * s, 1.50, -0.105),
                    Vec3::new(0.050 * s, 1.39, -0.140),
                    Vec3::new(0.030 * s, 1.275, -0.150),
                ],
                if w.detail.small() { 24 } else { 10 },
            );
            // Under it is the fleece, and at both ends the bib.
            let under = |p: Vec3| coat.away(p).min(away(p).max(beyond(p)));
            out.band(
                &under,
                &brace,
                |_| 0.0155,
                0.0060,
                false,
                |p, n, at| {
                    let mut c = Corner::new(p, n, Slot::Trousers, coat::hold(form, p));
                    c.open = form.open(p, n);
                    (c.cloth, c.second, c.trim) = (at, 0.2, 0.2);
                    c
                },
            );
        }
    }
    out.sized(form)
}
