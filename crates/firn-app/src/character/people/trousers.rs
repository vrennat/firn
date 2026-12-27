//! Loose shell trousers: one field for the seat and both legs, so that the
//! crotch is cloth and not two pipes. The knees are cut bent, the cloth stacks
//! over the boots, and each leg creases in its own way.

use super::body::{Form, SIDES};
use super::coat::FOLDS;
use super::field::{Fold, Tube, between, blend, bump, curve, hash, mix, step};
use super::material::{Material, Slot, Weave};
use super::net::{Skin, lines};
use super::sew::{Corner, Piece, path};
use super::{Detail, Kind, Style, Wearer};
use crate::character::look::{Look, Part};
use glam::{Vec2, Vec3};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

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
    let shell = Material::of(look.part(Part::Trousers), Weave::Shell).cloth();
    let shell = shell.folds(FOLDS).gloss(0.09).piping(0.002);
    vec![(Slot::Trousers, shell.fit(form.up(0.145), form.up(0.985)))]
}

const TOP: f32 = 1.12;
/// Where the trousers end under the jacket.
const WAIST: f32 = 1.055;
const LOW: f32 = 0.77;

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
                d = blend(d, self.leg[1 - near].away(p), 0.022);
            }
            d = blend(d, self.seat.away(p), 0.045);
        }
        // Tucked in where the coat covers it, and well inside of it in the crease
        // of the hip.
        d + 0.018 * step(0.900, 0.945, p.y) + 0.030 * step(0.955, 1.03, p.y)
    }

    fn beyond(&self, p: Vec3) -> f32 {
        let a = p.x.abs() - 0.145;
        let cuff = 0.150 + 0.020 * step(-0.02, 0.06, p.z) + 0.006 * (a * 40. + p.x * 11.).sin();
        (p.y - WAIST).max(cuff - p.y)
    }

    fn make(&self, w: &Wearer) -> Piece {
        let form = w.form;
        let (gap, target) = match w.detail {
            Detail::Close => (0.0165, 4350),
            Detail::Near => (0.0185, 3000),
            Detail::Middle => (0.028, 2000),
            Detail::Far => (0.045, 650),
        };
        // Closer lines in the fork, where the cloth stacks and behind the knees.
        let x = lines(-0.30, 0.30, |x| gap * mix(1., 0.55, bump(x / 0.07)));
        let y = lines(0.12, WAIST + 0.03, |y| {
            let knee = bump((y - 0.60) / 0.12);
            let fork = bump((y - 0.77) / 0.07);
            gap * mix(1.05, 0.72, step(0.46, 0.38, y).max(knee).max(fork))
        });
        let z = lines(-0.225, 0.185, |_| gap);
        let away = |p: Vec3| self.away(p);
        let beyond = |p: Vec3| self.beyond(p);
        let mut skin = Skin::net([&x, &y, &z], &away);
        skin.cut(&away, &beyond);
        // The coat covers the seat, but the crease of the hip bends it.
        skin.thin(target, |p| {
            let crease = step(-0.06, 0.02, p.z);
            mix(1., mix(0.15, 0.9, crease), step(0.90, 0.94, p.y))
        });
        skin.rest(&away);
        skin.soften(&away, gap * 0.45);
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
                let at = |deg: f32, y: f32| {
                    let along = (form.hip[side].y - y) / (form.hip[side].y - form.ankle[side].y);
                    self.leg[side].point(along * self.leg[side].length, deg.to_radians())
                };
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
                        (c.seam, c.second, c.loose) = (0.2, -0.2, 0.);
                        c
                    },
                );
                // A pocket before it, under a flap.
                let flap = path(&[at(28., 0.795), at(52., 0.788), at(76., 0.795)], 8);
                out.band(
                    &away,
                    &flap,
                    |_| 0.026,
                    0.0045,
                    false,
                    |p, n, q| {
                        let mut c = self.corner(form, p, n, side);
                        c.cloth = Vec2::new(q.x + 0.5 * s, q.y);
                        c.seam = q.x + 0.018;
                        c.loose = 0.1;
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
        // The knee and the lower end, highest on the inside, are of a tougher cloth.
        let knee = Vec2::new(between(s.angle, 0.05) * 0.085, p.y - 0.575);
        let patch = 0.075 - (Vec2::new(knee.x, knee.y * 0.62)).length();
        let scuff = 0.225 + 0.085 * step(1.35, 0.25, inner) - p.y;
        c.second = patch.max(scuff);
        // A seam runs down the middle of the seat and round the patches. It changes
        // its sign where it runs and nowhere else, so its left is above 0 all over.
        c.seam = if p.x > 0. { -c.second } else { c.second };
        if p.y > 0.735 && p.x.abs() < c.seam.abs() {
            c.seam = p.x;
        }
        c.loose = 0.5 + 0.3 * step(0.40, 0.25, p.y);
        c
    }
}

/// The seat: two rounds with a hollow between them, under which the cloth goes on
/// to the legs. It ends at the crotch.
fn seat(form: &Form) -> Tube {
    const ROWS: usize = 28;
    let cut: Vec<_> = (0..ROWS)
        .map(|r| {
            let y = mix(TOP, LOW, r as f32 / (ROWS - 1) as f32);
            let ease = mix(0.014, 0.009, step(0.90, 0.99, y));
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
            cut[r.min(ROWS - 1)].radius(angle) - split + round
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

fn leg(form: &Form, side: usize) -> Tube {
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
            r * mix(1., thick, step(0.2, 0.45, y))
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
                },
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
            (deg + 175. + 25. * j(k + 110), y - 0.004 + 0.014 * j(k + 119)),
            0.016 * j(k + 128),
            (0.017, 0.021),
            (0.015, 0.014),
        );
    }
    tube
}
