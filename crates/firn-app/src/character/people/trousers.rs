//! Loose shell trousers: one field for the seat and both legs, so that the
//! crotch is cloth and not two pipes. The knees are cut bent, the cloth stacks
//! over the boots, and each leg creases in its own way.

use super::body::{Form, SIDES};
use super::field::{Fold, Tube, between, blend, bump, curve, hash, mix, step};
use super::material::{Material, Slot, Weave};
use super::net::{Skin, lines};
use super::sew::{Corner, Piece, path};
use super::{Detail, Kind, Style, Wearer};
use crate::character::look::{Look, Part};
use glam::{Vec2, Vec3};
use std::f32::consts::{FRAC_PI_2, TAU};

const SHELL: u8 = 0;

pub const KIND: Kind = Kind {
    styles: &[
        Style {
            name: "Shell",
            like: SHELL,
        },
        Style {
            name: "Baggy",
            like: SHELL,
        },
        Style {
            name: "Slim",
            like: SHELL,
        },
        Style {
            name: "Bib",
            like: SHELL,
        },
    ],
    pieces: &[(&[Part::Trousers], |w| Trousers::new(w.form).make(w))],
    paint,
};

fn paint(look: &Look, form: &Form) -> Vec<(Slot, Material)> {
    let shell = Material::of(look.part(Part::Trousers), Weave::Shell);
    let shell = shell.folds(0.0042).gloss(0.09).piping(0.002);
    vec![(Slot::Trousers, shell.fit(form.up(0.145), form.up(0.985)))]
}

const TOP: f32 = 1.12;
const LOW: f32 = 0.79;

struct Trousers {
    seat: Tube,
    leg: [Tube; 2],
}

fn odd(seed: u32, k: u32) -> f32 {
    hash(seed.wrapping_mul(173) + k + 9) * 2. - 1.
}

impl Trousers {
    fn new(form: &Form) -> Self {
        Self {
            seat: seat(form),
            leg: [0, 1].map(|side| leg(form, side)),
        }
    }

    fn away(&self, p: Vec3) -> f32 {
        let near = usize::from(p.x < 0.);
        let mut d = self.leg[near].away(p);
        if p.y > 0.72 {
            if p.x.abs() < 0.07 {
                d = blend(d, self.leg[1 - near].away(p), 0.03);
            }
            d = blend(d, self.seat.away(p), 0.05);
        }
        // Tucked in where the coat covers it.
        d + 0.018 * step(0.900, 0.945, p.y)
    }

    fn beyond(&self, p: Vec3) -> f32 {
        let a = p.x.abs() - 0.145;
        let cuff = 0.150 + 0.020 * step(-0.02, 0.06, p.z) + 0.006 * (a * 40. + p.x * 11.).sin();
        (p.y - 0.985).max(cuff - p.y)
    }

    fn make(&self, w: &Wearer) -> Piece {
        let form = w.form;
        let (gap, target) = match w.detail {
            Detail::Close => (0.0165, 4350),
            Detail::Near => (0.0185, 3000),
            Detail::Middle => (0.028, 2000),
            Detail::Far => (0.045, 650),
        };
        let x = lines(-0.30, 0.30, |_| gap);
        // Closer lines where the cloth stacks and behind the knees.
        let y = lines(0.12, 1.01, |y| {
            gap * mix(1.05, 0.78, step(0.46, 0.38, y).max(bump((y - 0.60) / 0.12)))
        });
        let z = lines(-0.225, 0.185, |_| gap);
        let away = |p: Vec3| self.away(p);
        let beyond = |p: Vec3| self.beyond(p);
        let mut skin = Skin::net([&x, &y, &z], &away);
        skin.cut(&away, &beyond);
        // The coat covers the seat.
        skin.thin(target, |p| if p.y > 0.92 { 0.12 } else { 1. });
        skin.rest(&away);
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
            for (side, s) in SIDES.into_iter().enumerate() {
                // A pocket on the outside of the thigh, under a flap.
                let at = |deg: f32, y: f32| {
                    let along = (form.hip[side].y - y) / (form.hip[side].y - form.ankle[side].y);
                    self.leg[side].point(along * self.leg[side].length, deg.to_radians())
                };
                let flap = path(&[at(38., 0.800), at(66., 0.792), at(98., 0.800)], 9);
                out.band(
                    &away,
                    &flap,
                    |_| 0.026,
                    0.0065,
                    false,
                    |p, n, q| {
                        let mut c = self.corner(form, p, n, side);
                        c.cloth = Vec2::new(q.x + 0.5 * s, q.y);
                        c.seam = q.x + 0.018;
                        c.loose = 0.1;
                        c
                    },
                );
                // Vent zip down the outer seam.
                let vent = path(
                    &[at(97., 0.735), at(94., 0.68), at(92., 0.61), at(92., 0.55)],
                    10,
                );
                out.band(
                    &away,
                    &vent,
                    |_| 0.0045,
                    0.0045,
                    false,
                    |p, n, _| {
                        let mut c = self.corner(form, p, n, side);
                        c.slot = Slot::Zip;
                        (c.seam, c.loose) = (0.2, 0.);
                        c
                    },
                );
            }
        }
        out.sized(form)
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
        let inner = between(s.angle, -FRAC_PI_2).abs();
        // The knee and the inside of the ankle are of a tougher cloth.
        let knee = Vec2::new(between(s.angle, 0.05) * 0.085, p.y - 0.575);
        let patch = 0.075 - (Vec2::new(knee.x, knee.y * 0.62)).length();
        let scuff = (0.055 - inner * 0.09).min(0.315 - p.y);
        c.second = patch.max(scuff);
        c.seam = if p.y > 0.38 { c.second } else { 0.192 - p.y };
        c.loose = 0.5 + 0.3 * step(0.40, 0.25, p.y);
        c
    }
}

fn seat(form: &Form) -> Tube {
    const ROWS: usize = 24;
    let cut: Vec<_> = (0..ROWS)
        .map(|r| {
            let y = mix(TOP, LOW, r as f32 / (ROWS - 1) as f32);
            let ease = mix(0.016, 0.009, step(0.88, 0.98, y));
            let low = curve(&[(0.79, 0.35), (0.82, 0.72), (0.86, 0.95), (0.90, 1.)], y);
            let mut s = form.trunk(y.max(0.86)).grown(ease);
            s.side *= mix(low, 1., 0.35);
            s.front *= low;
            s.back *= low;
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
            // The seat is two halves.
            let split = 0.010
                * bump(between(angle, std::f32::consts::PI) / 0.35)
                * bump((TOP - a - 0.90) / 0.10);
            cut[r.min(ROWS - 1)].radius(angle) - split
        },
    );
    // Drawn from the crotch up to the hips.
    for (k, s) in SIDES.into_iter().enumerate() {
        for i in 0..3u32 {
            let j = odd(k as u32 + 40, i);
            tube.fold(
                &Fold {
                    from: (s * (8. + 5. * j), TOP - 0.85),
                    to: (
                        s * (48. + 14. * i as f32 + 6. * j),
                        TOP - 0.865 - 0.028 * i as f32,
                    ),
                    bow: s * 0.010 * j,
                    wide: (0.011, 0.022),
                    high: (0.008, 0.009),
                },
                300 + 10 * k as u32 + i,
            );
        }
    }
    tube
}

fn leg(form: &Form, side: usize) -> Tube {
    let s = SIDES[side];
    let (from, to) = (form.hip[side], form.ankle[side]);
    let high = from.y - to.y;
    let at = |y: f32| (from.y - y) / high;
    let long = (to - from).length();
    // Heights of the cut: half widths outside, inside, in front and behind.
    let thick = mix(1., form.limb, 0.8);
    let hips = mix(0., 0.006, form.woman);
    #[rustfmt::skip]
    let rows: [(f32, [f32; 4]); 11] = [
        (0.14, [0.090, 0.086, 0.118, 0.112]),
        (0.19, [0.089, 0.085, 0.108, 0.110]),
        (0.24, [0.087, 0.083, 0.101, 0.106]),
        (0.31, [0.084, 0.080, 0.094, 0.103]),
        (0.42, [0.081, 0.078, 0.086, 0.104]),
        (0.52, [0.078, 0.075, 0.086, 0.094]),
        (0.60, [0.080, 0.077, 0.098, 0.086]),
        (0.70, [0.088, 0.087, 0.104, 0.096]),
        (0.80, [0.094, 0.095, 0.110, 0.110]),
        (0.88, [0.086, 0.092, 0.100, 0.112]),
        (1.04, [0.060, 0.070, 0.075, 0.095]),
    ];
    let mut tube = Tube::new(
        [from, to],
        [Vec3::Z, Vec3::X * s],
        72,
        |_| Vec2::ZERO,
        |a, angle| {
            let y = from.y - a / long * high;
            let half = |k: usize| {
                let line: [(f32, f32); 11] = std::array::from_fn(|i| (rows[i].0, rows[i].1[k]));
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
            let big = mix(1., thick, step(0.2, 0.45, y));
            r * big
        },
    )
    .domed();
    tube.slack(0.014, 0.085, 5. + 11. * side as f32);
    let mut seed = 400 + 100 * side as u32;
    let base = seed;
    let long_at = |y: f32| at(y) * long;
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
                },
                seed,
            );
        };
    let j = |k: u32| odd(base, k);
    // From the crotch down across the thigh.
    for k in 0..3u32 {
        press(
            (-62. + 6. * j(k), 0.835 - 0.012 * k as f32),
            (
                18. + 26. * k as f32 + 9. * j(k + 5),
                0.80 - 0.085 * k as f32,
            ),
            0.016 * j(k + 9),
            (0.015, 0.032),
            (0.014, 0.0160),
        );
    }
    // Behind, under the seat.
    for k in 0..3u32 {
        press(
            (236. + 8. * j(k + 14), 0.835 - 0.025 * k as f32),
            (150. + 14. * j(k + 17), 0.79 - 0.045 * k as f32),
            -0.018,
            (0.015, 0.026),
            (0.013, 0.0140),
        );
    }
    // Long falls from hip to knee.
    for k in 0..4u32 {
        let deg = 60. + 74. * k as f32 + 16. * j(k + 20);
        press(
            (deg, 0.79 + 0.02 * j(k + 24)),
            (deg - 30. + 22. * j(k + 28), 0.625 + 0.02 * j(k + 32)),
            0.012 * j(k + 36),
            (0.019, 0.026),
            (0.0115, 0.0125),
        );
    }
    // Bunched behind the knee, and drawn round it to the front.
    for k in 0..6u32 {
        let y = 0.655 - 0.027 * k as f32 + 0.008 * j(k + 40);
        press(
            (118. + 14. * j(k + 44), y + 0.016 * j(k + 48)),
            (246. + 14. * j(k + 52), y + 0.018 * j(k + 56)),
            -0.016 + 0.010 * j(k + 60),
            (0.0135, 0.016),
            (0.0165, 0.0150),
        );
    }
    for k in 0..4u32 {
        let (way, up) = (
            if k & 1 == 0 { 1. } else { -1. },
            if k < 2 { 1. } else { -1. },
        );
        press(
            (way * (30. + 8. * j(k + 64)), 0.578 + 0.034 * up),
            (
                way * (112. + 14. * j(k + 68)),
                0.590 + up * (0.085 + 0.02 * j(k + 72)),
            ),
            way * up * 0.018,
            (0.015, 0.026),
            (0.0125, 0.0145),
        );
    }
    // Slants down the shin.
    for k in 0..4u32 {
        let deg = 90. * k as f32 + 40. * j(k + 76);
        press(
            (deg, 0.50 + 0.02 * j(k + 80)),
            (
                deg + 70. * if side == 0 { 1. } else { -1. },
                0.385 + 0.02 * j(k + 84),
            ),
            0.014 * j(k + 88),
            (0.017, 0.022),
            (0.0130, 0.0130),
        );
    }
    // Stacked over the boot: broken rings that lean against each other.
    for k in 0..9u32 {
        let deg = 137.5 * k as f32 + 24. * j(k + 92);
        let y = 0.375 - 0.0215 * k as f32;
        press(
            (deg, y + 0.010 * j(k + 101)),
            (deg + 150. + 35. * j(k + 110), y + 0.016 * j(k + 119)),
            0.020 * j(k + 128),
            (0.0145, 0.0165),
            (0.0175, 0.0150),
        );
    }
    tube
}
