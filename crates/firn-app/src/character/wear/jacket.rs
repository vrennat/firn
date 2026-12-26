//! Jackets. Each is a [`Cut`]: lengths and room in numbers, and what is sewn on.

use super::cloth::{Grid, Node, Surface, curve, gather, mix, noise, step};
use super::figure::{Figure, SIDES, Slice, Trunk};
use super::material::{Material, RUBBER, Slot, Weave, shade};
use super::{Maker, Style};
use crate::character::look::Part;
use crate::character::skeleton::{ARM_OUT, Bone};
use glam::{Vec2, Vec3};
use std::f32::consts::{FRAC_PI_2, PI};

/// Heights are those of the 1.80 m skier: hips 1.04, waist 1.19, armpits 1.38,
/// shoulders 1.50, chin 1.61. Room is added to the body, m.
struct Cut {
    hem: f32,
    /// Room at the hem, waist, chest and shoulders.
    room: [f32; 4],
    /// Room at the upper arm, elbow, forearm and cuff.
    sleeve: [f32; 4],
    collar: f32,
    collar_room: f32,
    hood: bool,
    /// Height of a quilted tube and how far it bulges.
    quilt: Option<(f32, f32)>,
    /// Elastic band at the hem and cuffs.
    band: f32,
    weave: Weave,
    /// Sleeves of the layer below show: a vest.
    vest: bool,
    front: Front,
    pockets: &'static [Pocket],
    /// Half the width of the piping.
    piping: f32,
    /// Distance into the second colour and distance to the piping, both with a
    /// sign, at a place on the 1.80 m skier.
    panels: fn(&Spot) -> (f32, f32),
}

#[derive(Clone, Copy, PartialEq)]
enum Front {
    Zip,
    /// Zip to the breastbone and a big pouch.
    Pouch,
}

/// A patch pocket: middle height, distance from the zip, half width and half
/// height, lean of the opening.
struct Pocket {
    y: f32,
    x: f32,
    half: [f32; 2],
    lean: f32,
    left: bool,
    right: bool,
}

/// Where a panel function is asked about.
struct Spot {
    p: Vec3,
    /// Down the sleeve: 0 shoulder, 1 elbow, 2 wrist. Below zero on the body.
    arm: f32,
    collar: bool,
}

const SHELL: Cut = Cut {
    hem: 0.908,
    room: [0.048, 0.046, 0.044, 0.020],
    sleeve: [0.029, 0.028, 0.027, 0.023],
    collar: 1.645,
    collar_room: 0.042,
    hood: true,
    quilt: None,
    band: 0.,
    weave: Weave::Shell,
    vest: false,
    front: Front::Zip,
    pockets: &[
        Pocket {
            y: 1.085,
            x: 0.112,
            half: [0.062, 0.070],
            lean: 0.12,
            left: true,
            right: true,
        },
        Pocket {
            y: 1.345,
            x: 0.098,
            half: [0.046, 0.058],
            lean: -0.2,
            left: true,
            right: true,
        },
    ],
    piping: 0.0035,
    // A yoke over the shoulders that dips in front, and dark forearms.
    panels: |s| {
        let v = 1.405 + 0.30 * (s.p.x.abs() - 0.06).max(0.) - if s.p.z < 0. { 0.02 } else { 0. };
        if s.arm >= 0. {
            return (0.40 - s.arm, (0.42 - s.arm) * 0.31);
        }
        (s.p.y - v, s.p.y - v + 0.007)
    },
};

const PUFFER: Cut = Cut {
    hem: 0.965,
    room: [0.046, 0.056, 0.055, 0.026],
    sleeve: [0.038, 0.037, 0.035, 0.024],
    collar: 1.652,
    collar_room: 0.048,
    hood: true,
    quilt: Some((0.094, 0.0145)),
    band: 0.030,
    weave: Weave::Nylon,
    vest: false,
    front: Front::Zip,
    pockets: &[],
    piping: 0.,
    panels: |s| {
        if s.arm >= 0. {
            (0.55 - s.arm, 0.2)
        } else {
            (s.p.y - 1.325, 0.2)
        }
    },
};

const ANORAK: Cut = Cut {
    hem: 0.915,
    room: [0.056, 0.060, 0.052, 0.023],
    sleeve: [0.034, 0.033, 0.031, 0.024],
    collar: 1.646,
    collar_room: 0.044,
    hood: true,
    quilt: None,
    band: 0.,
    weave: Weave::Shell,
    vest: false,
    front: Front::Pouch,
    pockets: &[],
    piping: 0.0035,
    // The classic: a broad band across chest and arms.
    panels: |s| {
        let off = (s.p.y - 1.375).abs();
        (0.062 - off, off - 0.081)
    },
};

const VEST: Cut = Cut {
    hem: 0.962,
    room: [0.046, 0.048, 0.047, 0.026],
    sleeve: [0.023, 0.023, 0.021, 0.018],
    collar: 1.624,
    collar_room: 0.034,
    hood: false,
    quilt: Some((0.090, 0.0155)),
    band: 0.030,
    weave: Weave::Nylon,
    vest: true,
    front: Front::Zip,
    pockets: &[],
    piping: 0.,
    panels: |_| (-0.2, 0.2),
};

const RACER: Cut = Cut {
    hem: 0.942,
    room: [0.038, 0.035, 0.035, 0.020],
    sleeve: [0.026, 0.025, 0.023, 0.020],
    collar: 1.635,
    collar_room: 0.030,
    hood: false,
    quilt: None,
    band: 0.036,
    weave: Weave::Shell,
    vest: false,
    front: Front::Zip,
    pockets: &[],
    piping: 0.006,
    // Dark sides and yoke, and lines that run down the sleeves.
    panels: |s| {
        if s.arm >= 0. {
            let line = s.p.z + 0.012;
            return (0.022 - line.abs(), line.abs() - 0.036);
        }
        let side = s.p.x.abs() - 0.125 - 0.10 * (1.2 - s.p.y).clamp(0., 0.25);
        let side = side.max(s.p.y - 1.495);
        (side, side + 0.013)
    },
};

const FLEECE: Cut = Cut {
    hem: 0.945,
    room: [0.036, 0.036, 0.032, 0.022],
    sleeve: [0.026, 0.026, 0.024, 0.018],
    collar: 1.640,
    collar_room: 0.032,
    hood: false,
    quilt: None,
    band: 0.030,
    weave: Weave::Fleece,
    vest: false,
    front: Front::Pouch,
    pockets: &[],
    piping: 0.0035,
    panels: |s| {
        let v = 1.375 + 0.12 * (s.p.x.abs() - 0.08).max(0.);
        if s.arm >= 0. {
            return (0.45 - s.arm, (0.475 - s.arm) * 0.31);
        }
        (s.p.y - v, s.p.y - v + 0.008)
    },
};

const CUTS: [&Cut; 6] = [&SHELL, &PUFFER, &ANORAK, &VEST, &RACER, &FLEECE];

pub(super) const STYLES: &[Style] = &[
    Style {
        name: "Shell",
        make: |m| sew(m, &SHELL),
    },
    Style {
        name: "Puffer",
        make: |m| sew(m, &PUFFER),
    },
    Style {
        name: "Anorak",
        make: |m| sew(m, &ANORAK),
    },
    Style {
        name: "Vest",
        make: |m| sew(m, &VEST),
    },
    Style {
        name: "Racer",
        make: |m| sew(m, &RACER),
    },
    Style {
        name: "Fleece",
        make: |m| sew(m, &FLEECE),
    },
];

/// The place of the fleece in the list. A bib is worn over it.
pub(super) const UNDER_BIB: u8 = 5;

/// Height of the lower edge on the 1.80 m skier.
pub(super) fn hem(style: u8) -> f32 {
    CUTS[usize::from(style).min(CUTS.len() - 1)].hem
}

/// Whether a hood hangs down the back.
pub(super) fn hooded(m: &Maker<'_>) -> bool {
    CUTS[usize::from(m.choice(Part::Jacket).style)].hood
        && m.choice(Part::Headwear).style != super::headwear::HOOD
}

/// Where the seam between collar and body runs.
pub(super) const NECKLINE: f32 = 1.578;

/// The outside of a jacket.
pub(super) fn coat(fig: &Figure, style: u8) -> Trunk {
    let cut = CUTS[usize::from(style).min(CUTS.len() - 1)];
    let s = fig.scale;
    let room = [
        (cut.hem, cut.room[0]),
        (1.19, cut.room[1]),
        (1.36, cut.room[2]),
        (1.50, cut.room[3]),
        (1.545, cut.room[3] * 0.9),
        (NECKLINE, cut.collar_room),
        (1.70, cut.collar_room),
    ];
    let heights = [
        cut.hem, 0.99, 1.06, 1.13, 1.20, 1.28, 1.36, 1.44, 1.50, 1.538, 1.562, NECKLINE, 1.605,
        1.66,
    ];
    Trunk(
        heights
            .iter()
            .map(|&y| {
                let body = fig.trunk.at(fig.up(y));
                let more = curve(&room, y) * s;
                // A band draws the hem in.
                let more = more - if y == cut.hem { cut.band * 0.35 } else { 0. };
                Slice {
                    square: mix(body.square, 0.9, 0.5),
                    ..body.grown(more)
                }
            })
            .collect(),
    )
}

/// How far the quilting stands out from [`coat`].
pub(super) fn puff(style: u8) -> f32 {
    CUTS[usize::from(style).min(CUTS.len() - 1)]
        .quilt
        .map_or(0., |q| q.1)
}

/// Half thickness of a sleeve, `t` as in [`Figure::arm_girth`]. A glove goes over it.
pub(super) fn sleeve_girth(fig: &Figure, style: u8, gloved: bool, t: f32) -> f32 {
    let cut = CUTS[usize::from(style).min(CUTS.len() - 1)];
    let puff = if cut.vest { 0. } else { puff(style) * 0.85 };
    (fig.arm_girth(t.max(0.)) + (sleeve_room(cut, t) + puff) * fig.scale) * drawn_in(gloved, t)
}

/// What is left of a sleeve that ends under the cuff of a glove.
fn drawn_in(gloved: bool, t: f32) -> f32 {
    if gloved {
        1. - 0.24 * step(1.40, 1.64, t)
    } else {
        1.
    }
}

/// Room of a sleeve on the 1.80 m skier.
fn sleeve_room(cut: &Cut, t: f32) -> f32 {
    curve(
        &[
            (-0.2, cut.sleeve[0] + 0.006),
            (0.35, cut.sleeve[0]),
            (1., cut.sleeve[1]),
            (1.5, cut.sleeve[2]),
            (1.90, cut.sleeve[3]),
        ],
        t,
    )
}

fn sew(m: &mut Maker<'_>, cut: &Cut) {
    let choice = m.choice(Part::Jacket);
    let mut cloth = Material::of(choice, cut.weave);
    if cut.weave == Weave::Shell {
        cloth = cloth.folds(0.013);
    }
    m.paint(Slot::Jacket, cloth.piping(cut.piping));
    let second = choice.dyes[1].linear();
    m.paint(
        Slot::Lining,
        if cut.vest {
            Material::new([second, choice.dyes[2].linear(), second], Weave::Knit)
                .pattern(choice.pattern)
        } else {
            Material::plain(shade(second, 0.45), Weave::Nylon)
        },
    );
    m.paint(
        Slot::Zip,
        Material::new([choice.dyes[2].linear(), RUBBER, RUBBER], Weave::Smooth)
            .gloss(0.62)
            .metal(0.55),
    );
    let mut body = Surface::default();
    let grid = trunk(m, cut, &mut body);
    m.add(&body);
    front(m, cut, &body, grid);
    if hooded(m) {
        hood(m, cut);
    }
}

/// A place on this skier as it would be on the 1.80 m skier.
fn standard(fig: &Figure, p: Vec3) -> Vec3 {
    Vec3::new(p.x / fig.scale, fig.down(p.y), p.z / fig.scale)
}

/// Body, collar and sleeves in one piece.
fn trunk(m: &Maker<'_>, cut: &Cut, s: &mut Surface) -> Grid {
    let fig = &m.fig;
    let size = fig.scale;
    let cols = m.n(36) / 4 * 4;
    // Rows follow the quilting, if there is any.
    let gap = match cut.quilt {
        Some((high, _)) if m.small() => high / 4.,
        _ => 0.70 / m.n(27) as f32,
    };
    // The fleece is tucked in under bibs. End it where both garments are
    // still driven by the torso, before the thighs start pulling on the seat.
    let low = if super::trousers::bib_over(m) {
        1.15
    } else {
        cut.hem
    };
    let rows = ((cut.collar - low) / gap).ceil() as usize + 1;
    let height = |r: usize| mix(low, cut.collar, r as f32 / (rows - 1) as f32);
    let quilt = |y: f32| match cut.quilt {
        Some((high, puff)) if y > low + cut.band && y < NECKLINE - 0.01 => {
            let t = ((y - low - cut.band) / high).fract();
            (puff * (PI * t).sin().powf(0.55), (t.min(1. - t)) * high)
        }
        _ => (0., 0.25),
    };
    // The holes for the sleeves.
    let reach = ((cols as f32) * 0.115).round().max(1.) as usize;
    let row_at = |y: f32| (0..rows).min_by_key(|&r| ((height(r) - y).abs() * 1e4) as i32);
    let (bottom, top) = (row_at(1.375).unwrap(), row_at(1.548).unwrap());
    let quarter = cols / 4;
    let inside = |r: usize, c: usize| {
        let side = |middle: usize| (middle - reach..middle + reach).contains(&c);
        (bottom..top).contains(&r) && (side(quarter) || side(3 * quarter))
    };
    let slot = Slot::Jacket;
    let pack_style = m.choice(Part::Pack).style;
    let grid = s.tube_with_holes(
        rows,
        cols,
        |r, a| {
            let y = height(r);
            let collar = step(NECKLINE, cut.collar, y);
            let front = a.cos();
            // The collar dips under the chin; shorter jackets drop slightly longer in back,
            // staying above the thigh-driven trouser zone (y >= 0.908).
            let max_drop = (low - 0.908).clamp(0., 0.020);
            let drop_tail = if !super::trousers::bib_over(m) {
                max_drop * step(low + 0.12, low, y) * (-front).max(0.)
            } else {
                0.
            };
            let y_here = y - 0.022 * collar * (front.max(0.)).powi(3) - drop_tail;
            let slice = m.coat.at(fig.up(y_here));
            let (puff, tube) = quilt(y);
            // Tucked under bibs, the fleece lies flat on `m.coat` without outer bell/blouse.
            let drape = if cut.quilt.is_none() && !super::trousers::bib_over(m) {
                let wave = (noise(Vec2::new(a * 2.0 + 7., y * 4.5)) - 0.30)
                    .max(-0.10 * step(1.12, 1.24, y));
                let bell = 0.008 * step(1.26, low + 0.03, y) * (0.6 + 0.4 * (-front).max(0.));
                let blouse = if cut.band > 0. {
                    0.007
                        * step(low + cut.band + 0.10, low + cut.band + 0.01, y)
                        * step(low, low + cut.band, y)
                } else {
                    0.
                };
                wave * 0.011 * step(1.32, 1.04, y) + bell + blouse
            } else {
                0.
            };
            // Pack straps press into the upper jacket and compress down baffles.
            let mut press = 0.;
            let mut strap_crease = 0.;
            if pack_style > 0 && !super::trousers::bib_over(m) {
                let x_std = slice.at(a).x.abs() / size;
                let shldr = step(0.044, 0.016, (x_std - 0.104).abs())
                    * step(1.29, 1.34, y)
                    * step(1.58, 1.53, y)
                    * f32::from(front > -0.35);
                let sternum = step(0.018, 0.005, (y - 1.375).abs())
                    * step(0.125, 0.085, x_std)
                    * f32::from(front > 0.2);
                let waist_belt = if pack_style >= 2 {
                    step(0.022, 0.007, (y - 1.135).abs()) * f32::from(front > -0.5)
                } else {
                    0.
                };
                let indent = shldr.max(sternum * 0.85).max(waist_belt * 0.55);
                press = indent * (0.0065 + 0.55 * puff);
                strap_crease = 0.35 * step(0.05, 0.45, indent) * (1. - step(0.7, 1., indent));
            }
            let p = slice.at(a) + slice.out(a) * (puff + drape - press) * size;
            let spot = Spot {
                p: standard(fig, p),
                arm: -1.,
                collar: y > NECKLINE,
            };
            let (second, trim) = panels(cut, &spot);
            let band = low + cut.band - y;
            let waist = step(0.16, 0.02, (y - 1.17).abs());
            let pits = step(0.12, 0.0, (y - 1.36).abs()) * (1. - front.abs());
            Node::new(p, slot, fig.coat_hold(p))
                .cloth(a * 0.2, y)
                .panels(second, trim)
                .seam(tube.min((y - NECKLINE).abs()).min(if cut.band > 0. {
                    band.abs()
                } else {
                    (y - low - 0.022).abs()
                }))
                .crease(
                    (0.35 + 0.42 * waist + 0.5 * pits + strap_crease - 0.55 * collar)
                        .clamp(0.1, 1.),
                )
                .snow(0.18 + 0.55 * step(1.42, 1.53, y) + 0.25 * step(1.00, 0.91, y))
                .open(1. - 0.35 * collar * step(-0.2, 0.7, front) - 0.18 * (press / 0.012).min(1.))
        },
        inside,
    );
    // Substantial rolled hem when worn outside; thin tucked edge inside bibs.
    let ring: Vec<_> = grid.row(0).collect();
    let hem_thick = if super::trousers::bib_over(m) {
        0.003
    } else {
        0.0095 * size
    };
    s.lip(&ring, Vec3::Y, 0.09 * size, hem_thick, Slot::Lining);
    let ring: Vec<_> = grid.row(rows - 1).collect();
    // The layer under the jacket closes the gap snugly around the neck.
    let lining = s.lip(
        &ring,
        Vec3::NEG_Y,
        0.045 * size,
        0.0085 * size,
        Slot::Lining,
    );
    s.cap(&lining[..cols], Vec3::Y, -0.006 * size);
    let rings = [0, 1].map(|side| {
        let middle = if side == 0 { quarter } else { 3 * quarter };
        sleeve(
            m,
            cut,
            s,
            grid,
            side,
            [bottom, top],
            [middle - reach, middle + reach],
        )
    });
    // One smooth shape where the pieces meet.
    let joints = fig.arm.map(|a| a[0]);
    let near = |p: Vec3, r: f32| {
        let d = joints
            .iter()
            .map(|j| j.distance(p))
            .fold(f32::MAX, f32::min);
        step(r, r * 0.45, d / size)
    };
    s.smooth(if m.small() { 4 } else { 1 }, |n| 0.6 * near(n.p, 0.19));
    s.soften_hold(if m.small() { 5 } else { 2 }, |n| 0.75 * near(n.p, 0.26));
    if m.small() {
        folds(m, cut, s);
    }
    if cut.vest {
        rings.iter().for_each(|ring| armhole(m, s, ring));
    }
    grid
}

/// How far down the sleeve the colours of the body reach, in upper arms.
const SHOULDER: f32 = 0.26;

fn panels(cut: &Cut, spot: &Spot) -> (f32, f32) {
    if spot.collar && !cut.vest {
        // Collars wear the second colour.
        return (0.2, 0.2);
    }
    let own = (cut.panels)(spot);
    if spot.arm < 0. || spot.arm > SHOULDER {
        return own;
    }
    // Lines run on from the body into the sleeve without a step.
    let body = (cut.panels)(&Spot { arm: -1., ..*spot });
    let t = step(0., SHOULDER, spot.arm);
    (mix(body.0, own.0, t), mix(body.1, own.1, t))
}

fn sleeve(
    m: &Maker<'_>,
    cut: &Cut,
    s: &mut Surface,
    trunk: Grid,
    side: usize,
    [bottom, top]: [usize; 2],
    [left, right]: [usize; 2],
) -> Vec<usize> {
    let fig = &m.fig;
    let size = fig.scale;
    let sign = SIDES[side];
    // Around the hole, starting under the arm.
    let mut ring = vec![];
    ring.extend((left..right).map(|c| trunk.at(bottom, c)));
    ring.extend((bottom..top).map(|r| trunk.at(r, right)));
    ring.extend((left + 1..=right).rev().map(|c| trunk.at(top, c)));
    ring.extend((bottom + 1..=top).rev().map(|r| trunk.at(r, left)));
    ring.rotate_left((right - left) / 2);
    let hole = ring.iter().map(|&i| s.nodes[i].p).sum::<Vec3>() / ring.len() as f32;
    let gloved = super::gloves::over(m.choice(Part::Gloves).style);
    let end = if gloved { 1.80 } else { 1.955 };
    let gap = match cut.quilt {
        Some((high, _)) if m.small() && !cut.vest => high / 4.,
        _ => 0.60 / m.n(24) as f32,
    };
    let length = 0.62 * 0.95;
    let rows = (length / gap).round() as usize;
    let ts: Vec<f32> = (0..rows)
        .map(|r| mix(-0.10, end, (r as f32 + 0.6) / (rows as f32 - 0.4)))
        .collect();
    let reach: Vec<f32> = ts.iter().map(|&t| step(-0.32, 0.22, t)).collect();
    let quilt = |t: f32| match cut.quilt {
        Some((high, puff)) if !cut.vest => {
            let along = (t * 0.3) / high;
            let k = along - along.floor();
            (
                puff * 0.85 * (PI * k).sin().powf(0.55),
                k.min(1. - k) * high,
            )
        }
        _ => (0., 0.25),
    };
    // From straight out of the body to along the arm.
    let turned = |t: f32| {
        let lean = (FRAC_PI_2 - ARM_OUT as f32) * step(-0.35, 0.3, t);
        let along = Vec3::new(sign * lean.cos(), -lean.sin(), 0.);
        (along, Vec3::new(sign * lean.sin(), lean.cos(), 0.))
    };
    let at = |k: usize, angle: f32| {
        let t = ts[k];
        let (_, up) = turned(t);
        let centre = if t < 0. {
            fig.arm[side][0].lerp(hole, -t * 1.5)
        } else {
            fig.along_arm(side, t)
        };
        let r = fig.arm_girth(t.max(0.)) + sleeve_room(cut, t) * size;
        let band = if cut.band > 0. {
            step(1.86, 1.92, t) * 0.008
        } else {
            0.
        };
        let tight = drawn_in(gloved, t);
        let r = (r + quilt(t).0 * size - band) * tight;
        // Cloth gathers under the forearm and stacks slightly above the cuff;
        // inner elbow carries compression pleats where the arm bends.
        let sag = (0.014 * step(0.95, 1.50, t) * step(1.96, 1.68, t)
            + 0.005 * step(1.55, 1.82, t) * (t * 28.).sin())
            * size
            * ((tight - 0.76) / 0.24).powi(2);
        let elbow_pleat = if cut.quilt.is_none() || cut.vest {
            0.0045 * step(0.26, 0., (t - 1.02).abs()) * angle.sin().max(0.) * (t * 38.).cos() * size
        } else {
            0.
        };
        let deep = 1.06;
        centre
            + up * angle.cos() * (r + elbow_pleat * 0.4)
            + Vec3::Z * angle.sin() * (r * deep + elbow_pleat)
            - up * sag * step(0.1, -1., angle.cos())
    };
    let slot = if cut.vest { Slot::Lining } else { Slot::Jacket };
    let grid = s.branch(&ring, [Vec3::Y, Vec3::Z], &reach, at, |r, angle, p| {
        let t = if r == 0 { -0.2 } else { ts[r - 1] };
        let mut spot = Spot {
            p: standard(fig, p),
            arm: t.max(0.),
            collar: false,
        };
        spot.p.z = p.z / size;
        let (second, trim) = if cut.vest {
            (-0.2, 0.2)
        } else {
            panels(cut, &spot)
        };
        let elbow = step(0.32, 0.02, (t - 1.02).abs());
        let cuff = step(1.52, 1.86, t);
        let hem = if cut.band > 0. { 1.87 } else { 1.90 };
        Node::new(p, slot, fig.arm_hold(t, side))
            .cloth(angle * 0.07, 1.5 - t * 0.3)
            .panels(second, trim)
            .seam(quilt(t).1.min((t - hem).abs() * 0.29).min(if r < 3 {
                (t + 0.10).abs() * 0.3
            } else {
                0.25
            }))
            .crease((0.36 + 0.54 * elbow + 0.44 * cuff).min(1.))
            .snow(0.18 + 0.45 * cuff + 0.38 * step(0.3, 0.9, angle.cos()) * step(0.55, 0.0, t))
    });
    let last: Vec<_> = grid.row(grid.rows - 1).collect();
    let (along, _) = turned(2.);
    s.lip(&last, -along, 0.06 * size, 0.008 * size, Slot::Lining);
    ring
}

/// Rounds the opening of a vest and sews a cushioned welt around it so the
/// down body stands clearly proud of the knit sweater sleeve underneath.
fn armhole(m: &Maker<'_>, s: &mut Surface, ring: &[usize]) {
    let n = ring.len();
    let near = [(0, 0.4), (1, 0.2), (n - 1, 0.2), (2, 0.1), (n - 2, 0.1)];
    let round = |k: usize| near.map(|(i, share)| s.nodes[ring[(k + i) % n]].p * share);
    let line: Vec<Vec3> = (0..n).map(|k| round(k).into_iter().sum()).collect();
    for (&i, &p) in ring.iter().zip(&line) {
        s.pull(i, p);
    }
    let scale = m.fig.scale;
    let path: Vec<_> = (0..=n)
        .map(|k| {
            let p = line[k % n];
            let out = Vec3::new(p.x * 0.35, 0.15, p.z * 0.5).normalize_or(Vec3::Y);
            (p + out * 0.0035 * scale, 0.0095 * scale)
        })
        .collect();
    let holds: Vec<_> = (0..=n).map(|k| s.nodes[ring[k % n]].hold).collect();
    s.cord(&path, Vec3::X, 1.15, m.n(8), |r, _| {
        Node::new(Vec3::ZERO, Slot::Jacket, holds[r])
            .panels(-0.2, 0.2)
            .snow(0.45)
    });
}

/// Folds big enough to change the outline: over the elbows, at the cuffs,
/// where the belt would sit. The shader adds the small ones.
fn folds(m: &Maker<'_>, cut: &Cut, s: &mut Surface) {
    if cut.quilt.is_some() && !cut.vest {
        return;
    }
    let tucked = super::trousers::bib_over(m);
    let depth = match cut.weave {
        Weave::Shell => 0.006,
        Weave::Fleece => 0.005,
        _ => 0.006,
    } * m.fig.scale;
    s.puff(|n, _| {
        let vest = cut.vest && n.slot == Slot::Jacket;
        if tucked && m.fig.down(n.p.y) < 1.32 {
            return 0.;
        }
        if n.crease <= 0.12 || vest || !matches!(n.slot, Slot::Jacket | Slot::Lining) {
            return 0.;
        }
        gather(n.cloth) * depth * n.crease
    });
}

/// Zip, flap and pockets.
fn front(m: &mut Maker<'_>, cut: &Cut, body: &Surface, grid: Grid) {
    let mut s = Surface::default();
    let size = m.fig.scale;
    // Stitch each tooth to the actual jacket after quilting and smoothing.
    // It must have the same joint weights too, especially under the chin.
    let tape: Vec<_> = (0..grid.rows)
        .map(|r| body.nodes[grid.at(r, 0)])
        .filter(|node| cut.front == Front::Zip || node.p.y >= m.fig.up(1.395))
        .collect();
    let n = tape.len();
    let path: Vec<_> = tape.iter().map(|node| (node.p, Vec3::Z)).collect();
    s.strap(
        &path,
        |_| 0.034 * size,
        0.003,
        |r| {
            Node::new(Vec3::ZERO, Slot::Jacket, tape[r].hold)
                .panels(tape[r].second, tape[r].trim)
                .crease(0.12)
        },
    );
    let over: Vec<_> = path.iter().map(|p| (p.0 + Vec3::Z * 0.003, p.1)).collect();
    s.strap(
        &over,
        |_| 0.010 * size,
        0.0025,
        |r| Node::new(Vec3::ZERO, Slot::Zip, tape[r].hold).snow(0.1),
    );
    if m.small() {
        // The puller.
        let (p, _) = over[n - 1];
        let hold = tape[n - 1].hold;
        let along = (over[n - 2].0 - p).normalize_or(Vec3::NEG_Y);
        let pull = [
            (p + Vec3::new(0., 0., 0.004), 0.004),
            (p + along * 0.013 + Vec3::new(0.001, 0., 0.008), 0.003),
            (p + along * 0.029 + Vec3::new(0.002, 0., 0.008), 0.005),
        ];
        s.cord(&pull, Vec3::X, 0.7, 6, |_, _| {
            Node::new(Vec3::ZERO, Slot::Zip, hold)
        });
    }
    if m.detail != super::Detail::Far {
        let pack = m.choice(Part::Pack).style > 0;
        // Straps lie where the chest pockets would be.
        for pocket in cut.pockets.iter().filter(|p| !pack || p.y < 1.2) {
            for (side, on) in [pocket.left, pocket.right].into_iter().enumerate() {
                if on {
                    pocket_on(m, cut, &mut s, pocket, SIDES[side]);
                }
            }
        }
        // A bib lies over the pouch.
        if cut.front == Front::Pouch && !super::trousers::bib_over(m) {
            pouch(m, cut, &mut s);
        }
    }
    m.add(&s);
}

/// A flat pocket with a flap that closes it.
fn pocket_on(m: &Maker<'_>, cut: &Cut, s: &mut Surface, p: &Pocket, sign: f32) {
    let size = m.fig.scale;
    let place = |x: f32, y: f32| {
        let y = m.fig.up(y);
        (y, m.coat.angle(y, sign * x * size, true))
    };
    let bag = |u: f32, v: f32| {
        let (u, v) = (u * 2. - 1., v * 2. - 1.);
        let y = p.y + v * p.half[1] - u * p.half[0] * p.lean;
        place(p.x + u * p.half[0], y)
    };
    let panel = |at: Vec3| {
        panels(
            cut,
            &Spot {
                p: standard(&m.fig, at),
                arm: -1.,
                collar: false,
            },
        )
    };
    m.patch(s, [m.n(7), m.n(7)], 0.011 * size, bag, |u, v, at| {
        let (second, trim) = panel(at);
        let edge = (0.5 - (u - 0.5).abs()).min(0.5 - (v - 0.5).abs()) * p.half[0] * 2.;
        Node::new(at, Slot::Jacket, Default::default())
            .cloth(at.x, at.y)
            .panels(second, trim)
            .seam(edge - 0.006)
            .crease(0.45)
            .snow(0.3)
    });
    let flap = |u: f32, v: f32| {
        let (u, v) = (u * 2. - 1., v);
        let half = p.half[0] * 1.07;
        let point = 0.010 * (1. - u.abs());
        let y = p.y + p.half[1] * (0.52 + 0.56 * v) - u * half * p.lean - point * (1. - v);
        place(p.x + u * half, y)
    };
    m.patch(s, [m.n(5), m.n(7)], 0.017 * size, flap, |u, v, at| {
        let edge = (0.5 - (u - 0.5).abs()).min(0.5 - (v - 0.5).abs()) * p.half[0] * 2.;
        Node::new(at, Slot::Jacket, Default::default())
            .cloth(at.x, at.y)
            .panels(0.2, 0.2)
            .seam(edge - 0.005)
            .crease(0.25)
            .snow(0.75)
    });
}

/// One pocket across the belly with slanted openings.
fn pouch(m: &Maker<'_>, cut: &Cut, s: &mut Surface) {
    let size = m.fig.scale;
    let bag = |u: f32, v: f32| {
        let u = u * 2. - 1.;
        let wide = mix(0.155, 0.105, v);
        let y = m.fig.up(mix(cut.hem.max(0.96) + 0.055, 1.245, v));
        (y, m.coat.angle(y, u * wide * size, true))
    };
    m.patch(s, [m.n(8), m.n(11)], 0.013 * size, bag, |u, v, at| {
        let spot = Spot {
            p: standard(&m.fig, at),
            arm: -1.,
            collar: false,
        };
        let (second, trim) = panels(cut, &spot);
        let edge = (0.5 - (u - 0.5).abs()).min(0.5 - (v - 0.5).abs()) * 0.2;
        Node::new(at, Slot::Jacket, Default::default())
            .cloth(at.x, at.y)
            .panels(second, trim)
            .seam(edge - 0.008)
            .crease(0.5)
            .snow(0.35)
    });
}

/// A hood that hangs folded behind the collar.
fn hood(m: &mut Maker<'_>, cut: &Cut) {
    let mut s = Surface::default();
    let size = m.fig.scale;
    let (rows, cols) = (m.n(17), m.n(14));
    let neck = m.coat.at(m.fig.up(NECKLINE + 0.004));
    let puff = if cut.quilt.is_some() { 1.12 } else { 1. };
    // A rucksack folds the lower half back up against the collar.
    let packed = m.choice(Part::Pack).style != 0;
    // Swept around the neck from one collarbone over the back to the other.
    let round = |r: usize| mix(-1.95, 1.95, r as f32 / (rows - 1) as f32);
    let grid = s.tube(rows, cols, |r, a| {
        let turn = round(r);
        let back = turn.cos().max(0.);
        let full = step(1.95, 1.1, turn.abs());
        let out = neck.out(PI - turn);
        let middle = neck.at(PI - turn) + (out * (0.008 + 0.021 * back) - Vec3::Y * 0.011) * size;
        // Full behind, where the bag of the hood sags down the back.
        let thick = (0.010 + 0.020 * full + 0.018 * back) * puff * size;
        let high = (0.010 + 0.020 * full + 0.026 * back.powi(2)) * puff * size;
        let fold = if packed {
            back * step(0.45, -0.85, a.cos())
        } else {
            0.
        };
        let sag = 0.060 * back.powi(3) * step(0.2, -1., a.cos()) * size * (1. - fold);
        let crumple = (noise(Vec2::new(turn * 3.1 + 5., a * 1.3)) - 0.5) * 0.016 * full * size;
        let p = middle
            + out * (a.sin() * thick + crumple)
            + Vec3::Y * (a.cos() * high * (1. - 0.46 * fold) - sag + (0.010 + 0.014 * full) * size);
        let hang = back * step(0.3, -0.9, a.cos()) * 0.8 * (1. - fold);
        let hold = m.fig.trunk_hold(middle - Vec3::Y * 0.05 * size);
        // The lining shows in the opening on top.
        let lining = step(0.5, 0.15, (a - 5.9).abs()) * full;
        Node::new(
            p,
            Slot::Jacket,
            hold.mix(super::cloth::Hold::one(Bone::Hood), hang),
        )
        .cloth(turn * 0.12, a * 0.05)
        .panels((lining - 0.5) * 0.02, 0.2)
        .seam((a.sin() * thick).abs() + if a.cos() > 0. { 0. } else { 0.2 })
        .crease(0.8)
        .snow(0.35 + 0.65 * step(-0.2, 0.7, a.cos()))
        .open(mix(1., 0.55, step(-0.3, -1., a.sin())))
    });
    for (row, way) in [(0, -1.), (rows - 1, 1.)] {
        let ring: Vec<_> = grid.row(row).take(cols).collect();
        let turn = round(row);
        let out = Vec3::new(turn.cos() * way, -0.4, turn.sin().abs());
        s.cap(&ring, out, 0.004);
    }
    m.add(&s);
}
