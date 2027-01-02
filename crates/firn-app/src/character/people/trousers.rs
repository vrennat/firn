//! Trousers: one field for the seat and both legs, so that the crotch is cloth
//! and not two pipes. The knees are cut bent, the cloth stacks over the boots, and
//! each leg creases in its own way. A [`Cut`] says how wide one is and what is
//! sewn on.

use super::body::{Form, SIDES};
use super::coat::{self, Coat, FOLDS, seams};
use super::field::{Fold, Tube, between, blend, bump, curve, hash, mix, step};
use super::material::{Material, Slot, Weave};
use super::net::{Skin, lines, settle};
use super::sew::{Corner, Piece, path};
use super::{Detail, Kind, Style, Wearer, pack};
use crate::character::look::{Look, Part};
use glam::{Quat, Vec2, Vec3};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

const SLIM_STYLE: u8 = 2;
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
            like: SLIM_STYLE,
        },
        Style {
            name: "Bib",
            like: BIB,
        },
    ],
    pieces: &[
        (&[Part::Trousers], plain),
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
    /// The knee is a panel of its own.
    knee: bool,
}

/// A place on a leg, for its panels.
struct Place {
    y: f32,
    /// Metres over the lower edge.
    up: f32,
    /// Metres round the leg from its front and from its outer side.
    front: f32,
    outer: f32,
    /// Radians from its inner side.
    inner: f32,
}

impl Place {
    /// A band all round the lower end, which goes up as a guard on the inside where the
    /// edges of the skis rub. The edge itself has the first colour again: a dark band that
    /// touched the boot would look like its shaft, and the trousers too short.
    fn scuff(&self, high: f32) -> f32 {
        (mix(0.255, high, step(1.5, 0.3, self.inner)) - self.y).min(self.up - 0.016)
    }

    /// Metres into the panel over the knee. Both its edges are bowed and run into the seams
    /// at the sides of the leg.
    fn knee(&self) -> f32 {
        let f = self.front * self.front;
        (0.645 - 3.6 * f - self.y).min(self.y - 0.462 - 4.4 * f)
    }
}

const SHELL: Cut = Cut {
    room: [0.; 3],
    folds: 1.,
    long: 0.,
    cargo: false,
    piping: 0.0030,
    // The lower end is of a tougher cloth, and a line runs down the outside.
    panels: |s| (s.scuff(0.300), s.outer),
    knee: true,
};

const BAGGY: Cut = Cut {
    room: [0.010, 0.017, 0.013],
    folds: 1.35,
    long: 0.012,
    cargo: true,
    piping: 0.,
    panels: |s| (s.scuff(0.290), 0.2),
    knee: true,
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
    knee: false,
};

const BIBS: Cut = Cut {
    room: [0.004, 0.006, 0.005],
    folds: 1.1,
    long: 0.004,
    cargo: false,
    piping: 0.0028,
    // Two lines, with the zip between them.
    panels: |s| (s.scuff(0.305), 0.034 - s.outer.abs()),
    knee: false,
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

/// Whether these trousers are a bib that is worn over this jacket.
pub fn bib_over(trousers: u8, jacket: u8) -> bool {
    trousers == BIB && jacket == coat::FLEECE
}

/// The outside of the coat, or of the bib where that lies over it.
pub fn outside<'a>(w: &'a Wearer) -> impl Fn(Vec3) -> f32 + 'a {
    let bib = bibbed(w).then(|| Coat::tucked(w));
    move |p| match &bib {
        Some(coat) => {
            let beyond = bib_beyond(p);
            (coat.away(p)).min((coat.body(p) - bib_out(beyond)).max(beyond))
        }
        None => w.coat().away(p),
    }
}

pub fn bibbed(w: &Wearer) -> bool {
    bib_over(w.style(Part::Trousers), w.style(Part::Jacket))
}

/// How far the bib lies over the fleece, m. Its edge is held down to it.
fn bib_out(beyond: f32) -> f32 {
    mix(0.004, 0.012, step(0., -0.045, beyond))
}

/// Above the bib.
fn bib_beyond(p: Vec3) -> f32 {
    let ahead = (p.z + 0.022) / p.x.hypot(p.z + 0.022).max(1e-3);
    let high = if ahead > 0. { 1.355 } else { 1.300 };
    p.y - mix(1.215, high, step(0.30, 0.86, ahead.abs()))
}

const TOP: f32 = 1.12;
/// Where the trousers end under the jacket.
const WAIST: f32 = 1.055;
const LOW: f32 = 0.77;

pub struct Trousers {
    cut: &'static Cut,
    seat: Tube,
    leg: [Tube; 2],
    /// Half of the gap between the legs below the fork, m. Heavy thighs run side by side
    /// for longer, and the net would stitch them together across a narrow one.
    gap: f32,
    /// The fleece under a bib that goes on over it.
    bib: Option<Coat>,
    /// The lower leg has a separate band of tougher cloth.
    scuff: bool,
    /// Too coarse for narrow edges and for the seams round a knee.
    far: bool,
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
            gap: 0.0045 + 0.020 * (w.form.girth - 1.).max(0.),
            bib: None,
            scuff: w.style(Part::Trousers) != SLIM_STYLE,
            far: w.detail == Detail::Far,
        }
    }

    /// With the upper part over the fleece.
    pub fn with_bib(w: &Wearer) -> Self {
        Self {
            bib: Some(Coat::tucked(w)),
            ..Self::new(w)
        }
    }

    /// The outside, filled, tucked in where the coat covers it and well inside of
    /// it in the crease of the hip.
    fn away(&self, p: Vec3) -> f32 {
        if let Some(fleece) = &self.bib {
            // Sewn in one: the seat goes on up to the waist and over the back.
            let over = step(0.885, 0.985, p.y);
            let up = if over > 0. {
                fleece.body(p) - bib_out(bib_beyond(p))
            } else {
                0.
            };
            // The seat has two halves, however tight the bib spans it.
            let half = bump(p.x / 0.055) * bump((p.y - 0.91) / 0.13) * step(-0.05, -0.10, p.z);
            return mix(self.cloth(p), up, over) + 0.012 * half;
        }
        self.cloth(p) + 0.022 * step(0.872, 0.925, p.y) + 0.026 * step(0.955, 1.03, p.y)
    }

    fn cloth(&self, p: Vec3) -> f32 {
        let near = usize::from(p.x < 0.);
        let mut d = self.leg[near].away(p);
        if p.y > 0.74 && p.x.abs() < 0.07 {
            let sewn = mix(0.004, 0.022, step(0.74, 0.79, p.y));
            d = blend(d, self.leg[1 - near].away(p), sewn);
        }
        if p.y > 0.72 {
            d = blend(d, self.seat.away(p).max(0.790 - p.y), 0.045);
        }
        // Below the fork the legs touch, but each is its own: the gap opens from below.
        // Far from the seat, which it would cut in two at the waist.
        let shut = step(0.730, 0.775, p.y) * (0.0300 + self.gap) + step(0.79, 0.90, p.y) * 0.2;
        let apart = self.gap - shut - p.x.abs();
        -blend(-d, -apart, 0.022)
    }

    /// The seat with one leg.
    fn half(&self, p: Vec3, side: usize) -> f32 {
        let leg = self.leg[side].away(p);
        if p.y > 0.72 {
            blend(leg, self.seat.away(p).max(0.790 - p.y), 0.045)
        } else {
            leg
        }
    }

    fn beyond(&self, p: Vec3) -> f32 {
        let top = match self.bib {
            Some(_) => bib_beyond(p),
            None => p.y - WAIST,
        };
        top.max(self.hem(p) - p.y)
    }

    /// Height of the lower edge.
    fn hem(&self, p: Vec3) -> f32 {
        let a = p.x.abs() - 0.145;
        0.150 - self.cut.long + 0.020 * step(-0.02, 0.06, p.z) + 0.006 * (a * 40. + p.x * 11.).sin()
    }

    pub fn skin(&self, detail: Detail) -> Skin {
        let (gap, target) = match detail {
            Detail::Close => (0.0165, 4250),
            Detail::Near => (0.0185, 2800),
            Detail::Middle => (0.028, 1900),
            Detail::Far => (0.045, 600),
        };
        let (top, target) = match self.bib {
            Some(_) => (1.38, target * 7 / 5),
            None => (WAIST + 0.03, target),
        };
        // Closer lines in the fork, where the cloth stacks and behind the knees.
        let x = lines(-0.30, 0.30, |x| gap * mix(1., 0.55, bump(x / 0.07)));
        let y = lines(0.12, top, |y| {
            let knee = bump((y - 0.60) / 0.12);
            let fork = bump((y - 0.80) / 0.10);
            gap * mix(1.05, 0.72, step(0.46, 0.38, y).max(knee).max(fork))
        });
        let z = lines(-0.235, 0.215, |_| gap);
        let away = |p: Vec3| self.away(p);
        let mut skin = Skin::net([&x, &y, &z], &away);
        skin.cut(&away, &|p| self.beyond(p));
        // The coat covers the seat, but the crease of the hip bends it.
        // Below it the seat turns under in a tuck, and shows its edge from behind.
        skin.thin(target, |p| {
            let crease = step(-0.06, 0.02, p.z);
            let under = 2.5 * bump((p.y - 0.83) / 0.09) * step(0.04, -0.04, p.z);
            let hidden = step(0.90, 0.94, p.y) * f32::from(u8::from(self.bib.is_none()));
            // One row of corners stays over the binding, or its line runs up long triangles.
            let bound = bump((p.y - self.hem(p) - 0.016 - 0.5 * gap) / (0.7 * gap));
            // Keep a row inside the scuff guard too. A triangle spanning both
            // edges interpolates the distance to the wrong one and cuts a notch.
            let keep = if self.scuff && !self.far {
                400. * (bound + bump((p.y - 0.218) / gap))
            } else {
                40. * bound
            };
            // The flat front of the trouser wraps around the kneecap
            // in a tuck. Keep enough rows through the bend to follow it.
            let front = step(0., 0.045, p.z);
            let kneecap = match detail {
                Detail::Close | Detail::Near => 32. * front * bump((p.y - 0.59) / 0.125),
                Detail::Middle | Detail::Far => 0.,
            };
            mix(1. + under + keep + kneecap, mix(0.15, 0.9, crease), hidden)
        });
        skin.rest(&away);
        skin.soften_by(&away, 0.5, 0.014);
        skin
    }

    /// Left or right leg, or what is above both of them.
    fn chart(&self, p: Vec3) -> usize {
        if self.bib.is_some() && p.y > BIB_FROM {
            2
        } else {
            usize::from(p.x < 0.)
        }
    }

    fn make(&self, w: &Wearer) -> Piece {
        let (form, skin) = (w.form, self.skin(w.detail));
        let beyond = |p: Vec3| self.beyond(p);
        let round = [self.leg[0].girth, self.leg[1].girth, BIB_GIRTH].map(|r| r * TAU);
        let corner = |p: Vec3, n: Vec3, chart: usize| self.corner(form, p, n, chart);
        let mut out = Piece::from_skin(&skin, |p| self.chart(p), &round, corner);
        for (upper, size) in [(false, [0.006, 0.05]), (true, [0.006, 0.02])] {
            let edge = |p: Vec3| {
                if (p.y > 0.6) == upper {
                    beyond(p)
                } else {
                    -0.02
                }
            };
            out.rim(&skin, &edge, size, |p, n, lining| {
                let mut c = self.corner(form, p, n, self.chart(p));
                if lining {
                    c.slot = Slot::Lining;
                    c.open = 0.35;
                }
                (c.seam, c.loose) = (0.2, 0.1);
                c
            });
        }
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
            // Above where the knee bends, or they would sink into the cloth.
            if self.cut.cargo {
                patch([58., 122.], 0.702, 0.054, 0.011, 0.2);
                patch([55., 125.], 0.750, 0.020, 0.016, 0.013);
                continue;
            }
            // A pocket under a flap.
            patch([24., 66.], 0.792, 0.026, 0.0045, 0.018);
            // A zip at the outside of the thigh lets air in.
            let vent = path(&[at(110., 0.775), at(109., 0.72), at(108., 0.665)], 7);
            out.band(
                &away,
                &vent,
                |_| 0.0045,
                0.0022,
                false,
                |p, n, _| {
                    let mut c = self.corner(form, p, n, side);
                    (c.seam, c.second, c.trim, c.loose) = (0.2, 0.2, 0.2, 0.);
                    c
                },
            );
        }
    }

    fn corner(&self, form: &Form, p: Vec3, n: Vec3, chart: usize) -> Corner {
        // Both are the same from the waist up, but for the arms.
        let hold = if p.y > 1.03 {
            coat::hold(form, p)
        } else {
            form.leg_hold(p)
        };
        let mut c = Corner::new(p, n, Slot::Trousers, hold);
        if chart == 2 {
            let round = p.x.atan2(p.z + 0.022);
            let h = 0.035;
            let own = ((self.away(p + n * h) / h) * 1.15 - 0.10).clamp(0., 1.);
            c.open = mix(0.42, 1., own);
            c.cloth = Vec2::new(round * BIB_GIRTH, p.y);
            c.snow = 0.8;
            // The lines at the outside of the legs go on up to the edge.
            let leg = &self.leg[usize::from(p.x < 0.)];
            let side = mix(
                between(leg.spot(p).angle, FRAC_PI_2) * leg.girth,
                between(round.abs(), FRAC_PI_2) * BIB_GIRTH,
                step(BIB_FROM, 1.08, p.y),
            );
            (c.second, c.trim) = (-0.2, 0.034 - side.abs());
            // Two halves, and bound along the top. The seam between them ends below that:
            // where two cross, the binding would have a notch.
            let under = -self.beyond(p) - 0.014;
            let middle = p.x.abs().max(0.03 - under) * p.x.signum();
            c.seam = seams(&[under, middle]);
            c.loose = 0.35;
            return c;
        }
        let s = self.leg[chart].spot(p);
        c.cloth = Vec2::new(s.angle * self.leg[chart].girth, p.y);
        let h = 0.035;
        let q = p + n * h;
        // Of its own folds. What the other leg hides changes with the pose, and the shader
        // knows that.
        let own = if p.y < 0.85 {
            self.half(q, chart)
        } else {
            self.away(q)
        };
        c.open = mix(0.42, 1., ((own / h) * 1.15 - 0.10).clamp(0., 1.));
        if p.y > 0.87 && self.bib.is_none() {
            // In the shade of the coat.
            c.open *= mix(1., 0.55, step(0.87, 0.93, p.y));
        }
        c.snow = 0.8;
        let round = |from: f32| between(s.angle, from) * self.leg[chart].girth;
        let place = Place {
            y: p.y,
            // From far away the narrow strip below the guard disappears.
            up: if self.far { 1. } else { p.y - self.hem(p) },
            front: round(0.05),
            outer: round(FRAC_PI_2),
            inner: between(s.angle, -FRAC_PI_2).abs(),
        };
        (c.second, c.trim) = (self.cut.panels)(&place);
        // A seam runs down the middle of the seat as far as the fork, and round the panels.
        let middle = p.x.abs().max(1.5 * (0.795 - p.y)) * p.x.signum();
        let knee = if self.cut.knee && !self.far {
            place.knee()
        } else {
            -0.2
        };
        c.seam = seams(&[-c.second, middle, -knee]);
        c.loose = 0.5 + 0.3 * step(0.40, 0.25, p.y);
        c
    }
}

/// Where the legs of a bib end and its upper part begins, and its mean radius.
const BIB_FROM: f32 = 0.93;
const BIB_GIRTH: f32 = 0.17;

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
            let split = 0.022 * bump(behind / 0.40) * bump((y - 0.865) / 0.12);
            let round = 0.011 * bump((behind.abs() - 0.62) / 0.55) * bump((y - 0.900) / 0.11);
            rows[r.min(ROWS - 1)].radius(angle) - split + round
        },
    );
    for (k, s) in SIDES.into_iter().enumerate() {
        // In front the cloth is drawn from the crotch up to the hips. They begin beside it:
        // where all ran together they made a knot.
        for (i, (from, to)) in [((20., 0.850), (74., 0.905)), ((30., 0.822), (92., 0.850))]
            .into_iter()
            .enumerate()
        {
            let j = odd(k as u32 + 40, i as u32);
            tube.fold(
                &Fold {
                    from: (s * (from.0 + 4. * j), TOP - from.1),
                    to: (s * (to.0 + 6. * j), TOP - to.1),
                    bow: -s * 0.010,
                    wide: (0.020, 0.032),
                    high: (0.006, 0.009),
                },
                300 + 10 * k as u32 + i as u32,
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
    (0.14, [0.102, 0.097, 0.127, 0.123]),
    (0.19, [0.099, 0.095, 0.118, 0.121]),
    (0.24, [0.095, 0.091, 0.109, 0.117]),
    (0.31, [0.090, 0.086, 0.099, 0.111]),
    (0.42, [0.086, 0.081, 0.090, 0.108]),
    (0.52, [0.081, 0.083, 0.093, 0.099]),
    (0.60, [0.082, 0.094, 0.104, 0.091]),
    (0.68, [0.086, 0.111, 0.110, 0.101]),
    (0.75, [0.089, 0.121, 0.112, 0.109]),
    (0.81, [0.091, 0.124, 0.112, 0.115]),
    (0.88, [0.088, 0.118, 0.102, 0.119]),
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
            // It never gets narrower than the shaft of a boot, which is as wide on anyone.
            let boot = Vec2::new(0.080 * si, if co > 0. { 0.093 } else { 0.097 } * co).length();
            let own = own.max(boot * step(0.47, 0.40, y));
            mix(own, own.max(r + room.max(0.)) + 0.006, fork)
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
            (-58. + 6. * j(k + 8), 0.800 - 0.030 * k_),
            (14. + 27. * k_ + 8. * j(k + 11), 0.780 - 0.076 * k_),
            0.014 * j(k + 14),
            (0.020, 0.038),
            (0.009, 0.014),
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
            (0.026, 0.036),
            (0.003, 0.012),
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
    // It stacks over the boot in three soft folds: over the instep, behind over the
    // calf and once more on the inside. Many small ones make the outline of the leg a saw.
    for (k, (deg, y)) in [(-62., 0.320), (112., 0.352), (205., 0.268)]
        .into_iter()
        .enumerate()
    {
        let k = k as u32;
        press(
            (deg + 14. * j(k + 92), y + 0.010 * j(k + 101)),
            (
                deg + 135. + 20. * j(k + 110),
                y - 0.016 + 0.012 * j(k + 119),
            ),
            0.014 * j(k + 128),
            (0.028, 0.036),
            (0.011, 0.010),
        );
    }
    tube
}

/// Trousers that go on under the jacket.
fn plain(w: &Wearer) -> Piece {
    if w.style(Part::Trousers) == BIB {
        return Piece::default();
    }
    Trousers::new(w).make(w)
}

/// A bib. Over a fleece it goes on up to the chest, with braces. Any other jacket
/// hides that.
fn bib(w: &Wearer) -> Piece {
    if w.style(Part::Trousers) != BIB {
        return Piece::default();
    }
    if !bibbed(w) {
        return Trousers::new(w).make(w);
    }
    let (form, bib) = (w.form, Trousers::with_bib(w));
    let mut out = bib.make(w);
    let mut upper = Piece::default();
    let away = |p: Vec3| bib.away(p);
    let corner = |p: Vec3, n: Vec3| {
        let mut c = bib.corner(form, p, n, 2);
        (c.trim, c.seam, c.loose) = (-0.2, 0.2, 0.1);
        c
    };
    let front = |x: f32, y: f32| settle(&away, Vec3::new(x, y, 0.16), 0.12).0;
    if w.detail.small() {
        // A zip down the front, and a pocket under a flap beside it.
        // The last stop turns into the cloth. Carry it past the bound edge.
        let zip: Vec<Vec3> = (0..26)
            .map(|i| front(0., 0.905 + 0.0185 * i as f32))
            .collect();
        upper.band(
            &away,
            &zip,
            |_| 0.0075,
            0.0040,
            false,
            |p, n, at| {
                let mut c = corner(p, n);
                (c.cloth, c.second, c.seam) = (at, 0.2, at.x);
                c
            },
        );
        for (y, half, lift, seam) in [(1.225, 0.046, 0.0045, 0.2), (1.268, 0.014, 0.0075, 0.008)] {
            let pocket: Vec<Vec3> = (0..8)
                .map(|i| front(0.026 + 0.0105 * i as f32, y))
                .collect();
            upper.band(
                &away,
                &pocket,
                |_| half,
                lift,
                false,
                |p, n, _| {
                    let mut c = corner(p, n);
                    c.seam = p.y - y + seam;
                    c
                },
            );
        }
    }
    // The straps of a pack hide the braces.
    if !pack::worn(w) {
        let under = outside(w);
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
            const HALF: f32 = 0.0155;
            upper.band(
                &under,
                &brace,
                |_| HALF,
                0.0060,
                false,
                |p, n, at| {
                    let mut c = Corner::new(p, n, Slot::Trousers, coat::hold(form, p));
                    (c.cloth, c.second, c.trim) = (at, 0.2, 0.2);
                    if w.detail.small() {
                        c.seam = HALF + s * at.x;
                    }
                    c
                },
            );
            if w.detail.small() {
                // A slide on the front of each brace, just above the bib.
                let (p, n) = settle(&under, brace[3], 0.08);
                upper.brick(
                    p + n * 0.008,
                    Quat::from_rotation_arc(Vec3::Z, n),
                    Vec3::new(0.020, 0.011, 0.005),
                    0.002,
                    |q, m| {
                        let mut c = Corner::new(q, m, Slot::Trousers, coat::hold(form, q));
                        c.second = 0.2;
                        c.trim = q.y - p.y;
                        c
                    },
                );
            }
        }
    }
    out.add(upper.sized(form));
    out
}
