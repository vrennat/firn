//! Trousers and bibs.

use super::cloth::{Node, Surface, curve, gather, mix, step};
use super::figure::{SIDES, Slice};
use super::material::{Material, Slot, Weave};
use super::{Maker, Style, jacket};
use crate::character::look::Part;
use glam::Vec3;
use std::f32::consts::{PI, TAU};

/// Room is added to the body, m.
struct Cut {
    /// Room at the hips, thigh, knee, calf and hem.
    room: [f32; 5],
    /// Height of the hem over the ankle in front, m. It hangs lower behind.
    hem: f32,
    weave: Weave,
    folds: f32,
    /// Reaches up over the chest when there is no jacket over it.
    bib: bool,
    cargo: bool,
    /// Distances into the second colour and the trim.
    panels: fn(&Spot) -> (f32, f32),
}

struct Spot {
    /// 0 at the hip, 1 at the knee, 2 at the ankle.
    t: f32,
    /// Metres around the leg from the outer seam, positive toward the front.
    outer: f32,
    /// Metres around the leg from the middle of the front.
    front: f32,
}

const SHELL: Cut = Cut {
    room: [0.028, 0.034, 0.035, 0.042, 0.052],
    hem: 0.034,
    weave: Weave::Shell,
    folds: 0.007,
    bib: false,
    cargo: false,
    // Reinforced kick-patch at lower inner/hem legs and a vent zip down the outer seam.
    panels: |s| {
        let edge = 1.54 + 0.45 * s.front.abs();
        (
            (s.t - edge) * 0.45,
            (0.006 - s.outer.abs())
                .min((s.t - 0.32) * 0.4)
                .min((1.18 - s.t) * 0.4),
        )
    },
};

const BAGGY: Cut = Cut {
    room: [0.038, 0.048, 0.054, 0.062, 0.068],
    hem: 0.024,
    weave: Weave::Shell,
    folds: 0.009,
    bib: false,
    cargo: true,
    panels: |s| ((s.t - 1.72) * 0.45, -0.2),
};

const SLIM: Cut = Cut {
    room: [0.020, 0.023, 0.025, 0.032, 0.044],
    hem: 0.048,
    weave: Weave::Shell,
    folds: 0.005,
    bib: false,
    cargo: false,
    // Subtle athletic side panel and thin seam piping.
    panels: |s| {
        let d = 0.036 + 0.008 * (s.t - 1.) - s.outer.abs();
        (d, 0.003 - (d + 0.001).abs())
    },
};

const BIB: Cut = Cut {
    room: [0.032, 0.040, 0.042, 0.050, 0.058],
    hem: 0.028,
    weave: Weave::Shell,
    folds: 0.0075,
    bib: true,
    cargo: false,
    // Articulated Cordura scuff cuff at the hem (no bullseye circles on the knees).
    panels: |s| ((s.t - 1.66) * 0.45, 0.005 - s.outer.abs()),
};

const CUTS: [&Cut; 4] = [&SHELL, &BAGGY, &SLIM, &BIB];

pub(super) const STYLES: &[Style] = &[
    Style {
        name: "Shell",
        make: |m| sew(m, &SHELL),
    },
    Style {
        name: "Baggy",
        make: |m| sew(m, &BAGGY),
    },
    Style {
        name: "Slim",
        make: |m| sew(m, &SLIM),
    },
    Style {
        name: "Bib",
        make: |m| sew(m, &BIB),
    },
];

/// Height of the crotch on the 1.80 m skier.
const CROTCH: f32 = 0.905;

/// Whether a style reaches up over the chest.
pub(super) fn bib(style: u8) -> bool {
    CUTS[usize::from(style).min(CUTS.len() - 1)].bib
}

/// Whether the trousers reach up over the jacket.
pub(super) fn bib_over(m: &Maker<'_>) -> bool {
    bib(m.choice(Part::Trousers).style) && m.choice(Part::Jacket).style == jacket::UNDER_BIB
}

fn sew(m: &mut Maker<'_>, cut: &Cut) {
    let choice = m.choice(Part::Trousers);
    m.paint(
        Slot::Trousers,
        Material::of(choice, cut.weave).folds(cut.folds),
    );
    let over = bib_over(m);
    let mut s = Surface::default();
    seat(m, cut, &mut s, over);
    if m.small() {
        s.puff(|n, _| {
            if n.crease <= 0.05 {
                return 0.;
            }
            gather(n.cloth) * cut.folds * n.crease
        });
    }
    m.add(&s);
    // Under a pack, the braces sit under the wider padded straps.
    if over && m.choice(Part::Pack).style == 0 {
        straps(m);
    }
    if cut.cargo && m.detail != super::Detail::Far {
        cargo(m, cut);
    }
}

/// Hips in one tube, which parts into two legs.
fn seat(m: &Maker<'_>, cut: &Cut, s: &mut Surface, over: bool) {
    let fig = &m.fig;
    let size = fig.scale;
    let cols = m.n(32) / 4 * 4;
    let rows = if over { m.n(18) } else { m.n(8) }.max(4);
    let top = |a: f32| {
        if over {
            // Chest-bib top sits cleanly across the chest and covers the tucked fleece under the arms.
            let front = a.cos();
            mix(
                1.265,
                if front > 0. { 1.395 } else { 1.33 },
                step(0.35, 0.80, front.abs()),
            )
        } else {
            1.10
        }
    };
    let hem = jacket::hem(m.choice(Part::Jacket).style);
    let slice = |y: f32| -> Slice {
        let body = fig.trunk.at(fig.up(y)).grown(cut.room[0] * size);
        let coat = m.coat.at(fig.up(y));
        if over {
            let coat = coat.grown(0.014 * size);
            let t = step(0.98, 1.11, y);
            return Slice {
                square: mix(body.square, coat.square, t),
                side: mix(body.side, coat.side.max(body.side), t),
                front: mix(body.front, coat.front.max(body.front), t),
                back: mix(body.back, coat.back.max(body.back), t),
                ..body
            };
        }
        // Never outside the jacket.
        let room = |b: f32, c: f32| if y > hem { b.min(c - 0.014 * size) } else { b };
        Slice {
            side: room(body.side, coat.side),
            front: room(body.front, coat.front),
            back: room(body.back, coat.back),
            ..body
        }
    };
    let grid = s.tube(rows, cols, |r, a| {
        let v = r as f32 / (rows - 1) as f32;
        let y = mix(CROTCH, top(a), v);
        let p = slice(y).at(a);
        let edge = (top(a) - y) * size;
        Node::new(p, Slot::Trousers, fig.coat_hold(p))
            .cloth(a * 0.17, y)
            .panels(-0.2, if over { 0.010 - edge } else { -0.2 })
            .seam(if over { edge - 0.018 } else { 0.25 }.min((a - PI).abs() * 0.15))
            .crease(0.55 * step(1.05, 0.95, y) + 0.2)
            .snow(0.35)
    });
    let ring: Vec<_> = grid.row(rows - 1).collect();
    s.lip(&ring, Vec3::NEG_Y, 0.05 * size, 0.004, Slot::Trousers);
    // The strip between the legs.
    let half = cols / 2;
    let steps = (cols / 6).max(2);
    let front = s.nodes[grid.at(0, 0)].p;
    let back = s.nodes[grid.at(0, half)].p;
    let strip: Vec<_> = (1..steps)
        .map(|i| {
            let t = i as f32 / steps as f32;
            let mut p = front.lerp(back, t);
            p.y -= 0.030 * size * (PI * t).sin();
            s.add(
                Node::new(p, Slot::Trousers, fig.coat_hold(p))
                    .crease(0.6)
                    .snow(0.3),
            )
        })
        .collect();
    for (side, sign) in SIDES.into_iter().enumerate() {
        let mut ring: Vec<usize> = if side == 0 {
            (0..=half).map(|c| grid.at(0, c)).collect()
        } else {
            (half..=cols).rev().map(|c| grid.at(0, c)).collect()
        };
        ring.extend(strip.iter().rev());
        leg(m, cut, s, &ring, side, sign);
    }
    let crotch = Vec3::new(0., fig.up(CROTCH), -0.02);
    let near = |p: Vec3| {
        let d = (p - crotch) * Vec3::new(0.55, 1., 0.8);
        step(0.16, 0.05, d.length() / size)
    };
    s.smooth(if m.small() { 4 } else { 1 }, |n| {
        if over && n.p.y > crotch.y + 0.05 {
            0.
        } else {
            0.55 * near(n.p)
        }
    });
}

fn leg(m: &Maker<'_>, cut: &Cut, s: &mut Surface, ring: &[usize], side: usize, sign: f32) {
    let fig = &m.fig;
    let size = fig.scale;
    let [hip, knee, ankle] = fig.leg[side];
    let hem = 1. + (knee.y - ankle.y - cut.hem) / (knee.y - ankle.y);
    let start = (hip.y - fig.up(CROTCH)) / (hip.y - knee.y);
    let rows = m.n(30);
    // Denser around the knee, where cloth bends most.
    let ts: Vec<f32> = (0..rows)
        .map(|i| {
            let u = (i + 1) as f32 / rows as f32;
            let v = u + 0.055 * (TAU * u).sin() * if m.small() { 1. } else { 0.5 };
            mix(start, hem, v)
        })
        .collect();
    let reach: Vec<f32> = ts
        .iter()
        .map(|&t| step(start - 0.10, start + 0.42, t))
        .collect();
    let room = |t: f32| {
        curve(
            &[
                (0., cut.room[0]),
                (0.5, cut.room[1]),
                (1., cut.room[2]),
                (1.45, cut.room[3]),
                (1.85, cut.room[4]),
            ],
            t,
        ) * size
    };
    let round = |t: f32| {
        // Always wide enough for the boot, which does not shrink with the
        // skier: its liner ends 0.26 m above the ankle on every leg.
        let over = (2. - t) * (knee.y - ankle.y);
        let boot = 0.104 * step(0.385, 0.265, over) + 0.012 * step(0.205, 0.085, over);
        (fig.leg_girth(t) + room(t)).max(boot)
    };
    let centre = |t: f32| {
        let mut c = fig.along_leg(side, t);
        c.z += (0.014 * step(0.55, 1., t) * step(1.5, 1.05, t) - 0.004 * step(1.4, 1.8, t)) * size;
        c
    };
    let across = Vec3::X * sign;
    let grid = s.branch(
        ring,
        [Vec3::Z, across],
        &reach,
        |k, a| {
            let t = ts[k];
            let r = round(t);
            let (si, co) = a.sin_cos();
            // Articulated knee fullness, crease behind the knee, and stacked
            // horizontal break folds where heavy ski pants rest on the boot cuff.
            let knee = 0.012 * step(0.24, 0., (t - 1.00).abs()) * co.max(0.) * size;
            let knee_back =
                0.0045 * step(0.22, 0., (t - 1.04).abs()) * (-co).max(0.) * (t * 36.).cos() * size;
            let stack =
                (0.0075 * step(1.40, 1.72, t) * (TAU * t * 4.2).sin() * (cut.room[4] / 0.055)
                    + 0.005 * step(1.75, hem, t))
                    * size;
            let heel = 0.022 * step(1.55, hem, t) * (0.5 - 0.5 * co) * size;
            centre(t)
                + across * si * (r + stack * 0.7)
                + Vec3::Z * co * (r * 1.06 + knee + knee_back + stack)
                - Vec3::Y * heel
        },
        |r, a, p| {
            let t = if r == 0 { start } else { ts[r - 1] };
            let girth = round(t);
            let wrap = |a: f32| a - (a / TAU).round() * TAU;
            let spot = Spot {
                t,
                outer: wrap(PI / 2. - a) * girth,
                front: wrap(a) * girth,
            };
            let (second, trim) = (cut.panels)(&spot);
            let bend = step(0.35, 0.05, (t - 1.02).abs());
            let low = step(1.40, 1.80, t);
            let seam = spot.outer.abs().min((hem - t).abs() * 0.45 - 0.014);
            let seam = seam.min(if t > 0.8 && t < 1.25 {
                // Shaped knee: two darts that meet at the outer seam.
                ((t - 1.02).abs() * 0.45 - 0.055 - spot.front.abs() * 0.15).abs()
            } else {
                0.25
            });
            Node::new(p, Slot::Trousers, fig.leg_hold(p, side))
                .cloth(spot.front.abs(), 1. - t * 0.45)
                .panels(second, trim)
                .seam(seam)
                .crease((0.28 + 0.54 * bend + 0.58 * low).min(1.))
                .snow(0.18 + 0.65 * step(1.38, 1.9, t) + 0.22 * bend)
        },
    );
    let last: Vec<_> = grid.row(grid.rows - 1).collect();
    s.lip(&last, Vec3::Y, 0.06 * size, 0.0085 * size, Slot::Trousers);
}

/// Braces of a bib, from chest to back.
fn straps(m: &mut Maker<'_>) {
    let mut s = Surface::default();
    for sign in SIDES {
        let path = m.over_shoulder(
            sign * 0.093,
            [1.36, 1.31],
            m.n(22).max(7),
            0.011 * m.fig.scale,
        );
        let holds: Vec<_> = path.iter().map(|p| m.fig.trunk_hold(p.0)).collect();
        s.strap(
            &path,
            |_| 0.038 * m.fig.scale,
            0.004,
            |r| {
                Node::new(Vec3::ZERO, Slot::Trousers, holds[r])
                    .panels(0.2, -0.2)
                    .crease(0.1)
                    .snow(0.6)
            },
        );
        if m.small() {
            let (p, out) = path[1];
            let hold = holds[1];
            s.lump(
                p + out * 0.006,
                glam::Quat::IDENTITY,
                Vec3::new(0.022, 0.014, 0.004) * m.fig.small,
                0.35,
                [4, 8],
                |_| Node::new(Vec3::ZERO, Slot::Zip, hold).snow(0.1),
            );
        }
    }
    m.add(&s);
}

/// Square pockets on the outside of the thighs.
fn cargo(m: &mut Maker<'_>, cut: &Cut) {
    let mut s = Surface::default();
    let fig = &m.fig;
    let size = fig.scale;
    for (side, sign) in SIDES.into_iter().enumerate() {
        for flap in [false, true] {
            let (n, lift) = if flap {
                (m.n(5), 0.020)
            } else {
                (m.n(7), 0.013)
            };
            let edge = |i: usize| match i {
                0 => (0., 0.),
                _ if i == n - 1 => (1., 0.),
                _ => ((i as f32 - 0.8) / (n as f32 - 2.6), 1.),
            };
            s.sheet(n, n, Vec3::X * sign, |r, c| {
                let ((v, up), (u, over)) = (edge(r), edge(c));
                let wide = if flap { 0.074 } else { 0.068 };
                let around = mix(-wide, wide, u) * size;
                let t = if flap {
                    mix(0.66, 0.52, v)
                } else {
                    mix(0.88, 0.545, v)
                };
                let girth =
                    fig.leg_girth(t) + curve(&[(0.5, cut.room[1]), (1., cut.room[2])], t) * size;
                let a = PI / 2. - around / girth;
                let high = if up * over > 0. { lift * size } else { -0.006 };
                let (si, co) = a.sin_cos();
                let p = fig.along_leg(side, t)
                    + (Vec3::X * sign * si + Vec3::Z * co * 1.06) * (girth + high)
                    + Vec3::Z * 0.006 * size;
                let rim = (0.5 - (u - 0.5).abs()).min(0.5 - (v - 0.5).abs()) * 0.13;
                Node::new(p, Slot::Trousers, fig.leg_hold(p, side))
                    .cloth(around, 1. - t * 0.45)
                    .panels(if flap { 0.2 } else { -0.2 }, -0.2)
                    .seam(rim - 0.006)
                    .crease(0.35)
                    .snow(if flap { 0.7 } else { 0.35 })
                    .open(if up * over == 0. { 0.45 } else { 1. })
            });
        }
    }
    m.add(&s);
}
