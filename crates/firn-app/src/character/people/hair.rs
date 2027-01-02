//! Hair: a cap on the skull that ends in a soft hairline, bunches that lie on it in
//! layers, and what hangs on the locks of `character/hair.rs`.

use super::body::{Form, Hold, SIDES};
use super::field::{bump, curve, hash, mix, noise, step};
use super::hats::{self, HEAD};
use super::head;
use super::material::{Material, Slot, Weave};
use super::net::slope;
use super::scalp::{MIDDLE, Scalp, around};
use super::sew::{Corner, Piece, path};
use super::{Detail, Kind, Style, Wearer, cover, face, pack};
use crate::character::hair::{self, Cut as Locks, Feel};
use crate::character::look::{Look, Part};
use crate::character::skeleton::{Bone, Skeleton};
use firn_sim::ski::{SkiPreset, SkiShape};
use glam::{Vec2, Vec3};
use std::f32::consts::{PI, TAU};
use std::sync::OnceLock;

const SHORT: u8 = 0;
const SHAVED: u8 = 1;
const BOB: u8 = 2;
const LONG: u8 = 3;
const PONYTAIL: u8 = 4;
const BRAIDS: u8 = 5;
const CURLS: u8 = 6;
const LOCS: u8 = 7;
const BALD: u8 = 8;

/// What hangs past the collar goes around the coat.
pub const HANGING: &[Part] = &[
    Part::Hair,
    Part::Headwear,
    Part::Face,
    Part::Jacket,
    Part::Pack,
    Part::Gloves,
];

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
            like: BOB,
        },
        Style {
            name: "Long",
            like: LONG,
        },
        Style {
            name: "Ponytail",
            like: PONYTAIL,
        },
        Style {
            name: "Braids",
            like: BRAIDS,
        },
        Style {
            name: "Curls",
            like: CURLS,
        },
        Style {
            name: "Locs",
            like: LOCS,
        },
        Style {
            name: "None",
            like: BALD,
        },
    ],
    pieces: &[(HANGING, make), (HANGING, hanging)],
    paint,
};

fn paint(look: &Look, _: &Form) -> Vec<(Slot, Material)> {
    let [main, ends, _] = look.part(Part::Hair).dyes.map(|d| d.linear());
    // The skin shows through at the hairline.
    vec![(
        Slot::Hair,
        Material::new([main, ends, face::skin_tone(look)], Weave::Hair).gloss(0.25),
    )]
}

/// Height of the hairline by the angle from the middle of the face, degrees and mm.
fn line(at: f32, woman: f32) -> f32 {
    let man = curve(
        &[
            (0., 149.),
            (12., 150.5),
            (26., 153.),
            (37., 146.),
            (47., 131.),
            (56., 113.),
            (63., 96.),
            (69., 76.),
            (76., 66.),
            (83., 70.),
            (90., 83.),
            (98., 91.),
            (108., 89.),
            (117., 76.),
            (127., 44.),
            (140., 16.),
            (158., 3.),
            (180., -2.),
        ],
        at,
    );
    // Rounder in front, and less of it before the ears.
    man - (2. + 7. * woman) * bump((at - 30.) / 24.) + 14. * woman * bump((at - 75.) / 13.)
}

/// How the hair on the skull itself lies, mm.
struct Cut<'a> {
    /// Hairs run away from here: the crown, or the band of a ponytail.
    from: Vec3,
    /// How thick it is over a place on the skin.
    thick: &'a dyn Fn(Vec3) -> f32,
    /// How far from the hairline it is as thick as that.
    rise: f32,
    /// How deep the furrows between bunches are, and how many go around.
    furrow: f32,
    bunches: f32,
    /// How far from the hairline the skin shows through, mm.
    fade: f32,
    /// Columns and rows, where it takes more than for a smooth one.
    grid: Option<(usize, usize)>,
}

const CROWN: Vec3 = Vec3::new(10., 187., -40.);
const TIE: Vec3 = Vec3::new(0., 58., -103.);
const LOW_TIE: Vec3 = Vec3::new(0., 4., -86.);

/// Under a hat there is less of it to see, and less to spend.
fn detail(w: &Wearer) -> Detail {
    if w.detail == Detail::Close && hats::worn(w) {
        Detail::Near
    } else {
        w.detail
    }
}

/// A corner of hair on the head at `p` mm.
fn hair(p: Vec3, n: Vec3) -> Corner {
    let mut c = Corner::new(head::at(p), n, Slot::Hair, HEAD);
    c.snow = 0.4;
    c
}

/// The hair on the skull, from the hairline to the top.
fn cap(w: &Wearer, scalp: &Scalp, cut: &Cut) -> Piece {
    let (cols, rows) = match w.detail {
        _ if cut.grid.is_some() => cut.grid.unwrap_or_default(),
        // Only its edge is seen under a hat.
        Detail::Close if hats::worn(w) => (40, 6),
        Detail::Near if hats::worn(w) => (28, 5),
        Detail::Close => (56, 10),
        Detail::Near => (44, 9),
        Detail::Middle => (26, 6),
        Detail::Far => (14, 4),
    };
    let top = Vec3::new(0., 96., -6.).normalize();
    let mut out = Piece::default();
    for r in 0..=rows {
        for k in 0..cols {
            let a = ((k as f32 + 0.5) / cols as f32 * 2. - 1.) * PI;
            let y = line(a.abs().to_degrees(), w.form.woman)
                + 5. * (noise(Vec2::new(a * 6., 3.)) - 0.5)
                + 3. * (noise(Vec2::new(k as f32 * 1.7, 3.)) - 0.5);
            // Straight up from the hairline to the top of the head.
            let flat = Vec3::new(a.sin() * 80., y - MIDDLE.y, a.cos() * 90.);
            let foot = scalp.on(MIDDLE + flat).0;
            let foot = Vec3::new(foot.x, y, foot.z) - MIDDLE;
            let t = match r {
                0 => 0.,
                1 => 0.03,
                // Closer rows where they are seen below a hat.
                _ => {
                    let up = (r - 2) as f32 / (rows - 2) as f32;
                    mix(0.075, 0.97, if hats::worn(w) { up.powf(1.8) } else { up })
                }
            };
            let from = foot.normalize();
            let angle = from.angle_between(top);
            let way = from * ((1. - t) * angle).sin() + top * (t * angle).sin();
            let (on, n) = scalp.on(MIDDLE + way);
            let far = t * angle * 95.;
            let to = on - cut.from;
            // Around the head from the crown, over it from the band.
            let turn = to.x.atan2(if cut.from.z < -80. { to.y } else { to.z });
            let wave = (turn * cut.bunches + 1.4 * (to.length() * 0.03 + 2. * turn).sin()).sin();
            let deep = step(0., cut.rise, far);
            // Its edge is well under the skin.
            let edge = if r == 0 { -6. } else { 0.5 };
            let far_off = if w.detail == Detail::Far { 3. } else { 0. };
            let thick = mix(edge, (cut.thick)(on) + far_off, deep) + cut.furrow * wave * deep;
            let mut c = hair(on + n * thick, n);
            c.cloth = Vec2::new(turn * 0.09, to.length() * 0.001);
            c.open = mix(1. - 0.12 * cut.furrow.min(3.), 1., 0.5 + 0.5 * wave);
            // The first few mm let the skin through.
            c.trim = (cut.fade - far) * 0.001;
            out.push(c);
        }
        for k in 0..if r == 0 { 0 } else { cols } {
            let id = |r: usize, k: usize| (r * cols + k % cols) as u32;
            let [a, b, c, d] = [id(r - 1, k), id(r - 1, k + 1), id(r, k + 1), id(r, k)];
            out.tris.extend([[a, b, c], [a, c, d]]);
        }
    }
    let ring = (rows * cols) as u32;
    for k in 1..cols as u32 - 1 {
        out.tris.push([ring, ring + k, ring + k + 1]);
    }
    out.wrap(TAU * 0.09);
    out
}

/// What a leaf of hair does on its way.
struct Bunch<'a> {
    /// Where it grows, how low and how long it gets at most, and half how wide it is, mm.
    from: Vec3,
    end: f32,
    long: f32,
    half: f32,
    /// How high it lies over the skin at its root, its middle and its tip, mm.
    lift: [f32; 3],
    /// Which way it goes at a place, after a share of its length.
    way: &'a dyn Fn(Vec3, f32) -> Vec3,
    /// It leaves the head below this height, mm.
    falls: f32,
    /// From a tip that runs out, 0, to one that was cut, 1.
    blunt: f32,
}

impl Bunch<'_> {
    /// Stops along it: place, way out and half its width, mm.
    fn stops(&self, scalp: &Scalp, parts: usize) -> Vec<(Vec3, Vec3, f32)> {
        // How far it is to its lower end.
        let ahead = |p: Vec3, up: Vec3, t: f32| {
            let way = (self.way)(p, t);
            let on = if p.y > self.falls {
                up * way.dot(up)
            } else {
                Vec3::ZERO
            };
            (way - on).normalize_or(Vec3::NEG_Y)
        };
        let (mut p, mut long) = (self.from, 0.);
        while long < self.long && p.y > self.end {
            let up = scalp.on(p).1;
            p += ahead(p, up, long / self.long) * 6.;
            long += 6.;
        }
        let mut p = self.from;
        let mut up = scalp.on(p).1;
        let stride = long / parts as f32;
        let mut stops = vec![];
        for i in 0..=parts {
            let t = i as f32 / parts as f32;
            let [a, b, c] = self.lift;
            let lift = mix(mix(a, b, t), mix(b, c, t), t) + (b - (a + c) * 0.5) * t * (1. - t);
            let place;
            if p.y > self.falls {
                let (on, n) = scalp.on(p);
                (p, up) = (on, n);
                place = on + n * lift;
            } else {
                // It hangs at the distance at which it left.
                let out = Vec3::new(p.x, 0., p.z + 12.).normalize_or(Vec3::NEG_Z);
                up = (up * 0.5 + out * 0.5 + Vec3::Y * 0.02).normalize();
                place = p + out * lift;
            }
            // From a narrow root to its fullest, then to its tip.
            let from = mix(0.35, 0.85, self.blunt);
            let end = ((t - from) / (1.03 - from)).max(0.).powi(2);
            let half = self.half * step(-0.35, 0.3, t) * (1. - end).max(0.03);
            stops.push((place, up, half));
            p += ahead(p, up, t) * stride;
        }
        stops
    }
}

/// A leaf of hair through stops in mm. Its edges go down into the hair below.
fn leaf(
    stops: &[(Vec3, Vec3, f32)],
    tall: f32,
    seed: u32,
    fine: bool,
    hold: &dyn Fn(Vec3) -> Hold,
    out: &mut Piece,
) {
    let across: &[f32] = if fine {
        &[-1., -0.55, 0., 0.55, 1.]
    } else {
        &[-1., 0., 1.]
    };
    let base = out.corners.len() as u32;
    let last = stops.len() - 1;
    let mut run = 0.;
    let own = hash(seed);
    for (i, &(p, up, half)) in stops.iter().enumerate() {
        let ahead = stops[(i + 1).min(last)].0 - stops[i.saturating_sub(1)].0;
        let side = up.cross(ahead).normalize_or(Vec3::X);
        let up = ahead.cross(side).normalize_or(up);
        run += if i > 0 {
            p.distance(stops[i - 1].0)
        } else {
            0.
        };
        for &x in across {
            let high = tall * half * (1. - 1.7 * x * x);
            let q = p + side * x * half + up * high;
            let mut c = hair(q, (up + side * x * 0.6).normalize());
            c.hold = hold(q);
            c.cloth = Vec2::new(x * half + own * 700., run + own * 90.) * 0.001;
            // Darker where it goes under its neighbours and at its root.
            let root = mix(0.72, 1., step(0., 0.3, i as f32 / last as f32));
            c.open = mix(1., 0.7, x * x) * root * mix(0.84, 1., own);
            out.push(c);
        }
    }
    let n = across.len() as u32;
    for i in 0..last as u32 {
        for k in 0..n - 1 {
            let (a, b) = (base + i * n + k, base + (i + 1) * n + k);
            out.tris.extend([[a, a + 1, b + 1], [a, b + 1, b]]);
        }
    }
}

/// The locks of a haircut as lines, mm on the head, and how the mesh hangs on them.
struct Lay(Vec<Vec<Vec3>>);

impl Lay {
    fn new(w: &Wearer, scalp: &Scalp) -> Self {
        // What hangs behind is in the hood when that is up.
        if cover::whole(w) || w.style(Part::Headwear) == hats::HOOD {
            return Self(vec![]);
        }
        let hat = hats::worn(w);
        // Around the head from ear to ear, straight down.
        let around = |top: f32, end: f32| {
            let line = |j: i32| {
                let a = 180. + 35. * j as f32;
                let down = |k: i32| {
                    let y = mix(top, end, k as f32 / 3.);
                    let (on, n) = scalp.on(spot(scalp, a, y.max(58.)));
                    let n = Vec3::new(n.x, 0., n.z).normalize_or(n);
                    Vec3::new(on.x, y, on.z) + n * 11.
                };
                (0..=3).map(down).collect()
            };
            (-3..=3).map(line).collect()
        };
        Self(match w.style(Part::Hair) {
            LONG => {
                let line = |j: i32| {
                    let u = j as f32 * 0.31;
                    let down = |k: i32| behind(w, scalp, u, mix(0.13, 0.97, k as f32 / 5.), 0.).0;
                    (0..=5).map(down).collect()
                };
                (-3..=3).map(line).collect()
            }
            PONYTAIL => {
                const PARTS: usize = 24;
                let spine = spine(w, PARTS);
                let line = |j: u32| {
                    let (s, c) = (j as f32 * TAU / 5. + 0.5).sin_cos();
                    let down = |k: usize| {
                        let i = 2 + k * (PARTS - 2) / 6;
                        let ahead = spine[(i + 1).min(PARTS)] - spine[i - 1];
                        let side = ahead.cross(Vec3::X).normalize_or(Vec3::Z);
                        let far = fat(w, i as f32 / PARTS as f32).max(6.) * 0.6;
                        spine[i] + (Vec3::X * s + side * c) * far
                    };
                    (0..=6).map(down).collect()
                };
                (0..5).map(line).collect()
            }
            BRAIDS => SIDES
                .map(|side| {
                    let line = plait(w, scalp, side, 32);
                    let line = (0..=8).map(|k| line[(4 + k * 7 / 2).min(32)]);
                    line.collect()
                })
                .into(),
            BOB => around(66., -16.),
            // From under the strap of the goggles.
            LOCS if hat => around(36., -40.),
            LOCS => around(66., -40.),
            CURLS => around(66., -12.),
            _ => vec![],
        })
    }

    /// What holds hair at `p`: the head above the locks, then the links next to it of those
    /// that are near.
    fn hold(&self, p: Vec3) -> Hold {
        let mut first = hair::FIRST;
        let mut pull = vec![];
        for line in &self.0 {
            let links = line.len() - 1;
            let on = |k: usize| {
                let along = line[k + 1] - line[k];
                let t = ((p - line[k]).dot(along) / along.length_squared()).clamp(0., 1.);
                (k, t, p.distance_squared(line[k] + along * t))
            };
            let near = (0..links).map(on).min_by(|a, b| a.2.total_cmp(&b.2));
            if let Some((k, t, far)) = near {
                let near = (far + 9.).powi(-2);
                let own = first + k;
                let (other, share) = match (k, t < 0.5) {
                    (0, true) => (Bone::Head.idx(), step(0., 0.5, t)),
                    (_, true) => (own - 1, 0.5 + t),
                    _ if k + 1 == links => (own, 1.),
                    _ => (own + 1, 1.5 - t),
                };
                pull.extend([(own, share * near), (other, (1. - share) * near)]);
            }
            first += links;
        }
        // Shares, not how near they are in all.
        let sum: f32 = pull.iter().map(|p| p.1).sum();
        if sum <= 0. {
            return HEAD;
        }
        Hold::places(pull.into_iter().map(|(b, s)| (b, s / sum)))
    }
}

/// How long a lock hangs free at `p`, for the wind in `skier.wgsl`: from `top` mm down.
fn free(corners: &mut [Corner], top: f32) {
    for c in corners {
        let y = (c.p - head::at(Vec3::ZERO)).y * 1000.;
        c.loose = ((top - y) / 250.).clamp(0., 1.);
    }
}

/// Without hair or headwear, the face mesh continues over the crown.
/// Keep the fitted cap under a hat, where it follows the lining.
pub fn bare_scalp(w: &Wearer) -> bool {
    w.style(Part::Hair) == BALD && !hats::worn(w) && !cover::whole(w)
}

fn make(w: &Wearer) -> Piece {
    if cover::whole(w) || bare_scalp(w) {
        return Piece::default();
    }
    let scalp = Scalp::new(w.form);
    let lay = Lay::new(w, &scalp);
    let mut out = Piece::default();
    let close = |thick| Cut {
        from: CROWN,
        thick,
        rise: 8.,
        furrow: 0.,
        bunches: 0.,
        fade: 6.,
        grid: None,
    };
    match w.style(Part::Hair) {
        SHAVED => out = cap(w, &scalp, &close(&|_| 3.6)),
        BALD => {
            out = cap(w, &scalp, &close(&|_| 0.3));
            for c in &mut out.corners {
                // Bare skin, away from all that is drawn on a face.
                (c.slot, c.cloth, c.trim, c.open) = (Slot::Skin, Vec2::new(0., 0.2), -0.02, 1.);
                c.loose = 0.2;
            }
        }
        PONYTAIL | BRAIDS => combed(w, &scalp, &mut out),
        BOB | LONG => parted(w, &scalp, &lay, &mut out),
        CURLS => curls(w, &scalp, &lay, &mut out),
        LOCS => locs(w, &scalp, &lay, &mut out),
        _ => short(w, &scalp, &mut out),
    }
    tucked(w, &scalp, out)
}

/// What goes down behind the shoulders or over them.
fn hanging(w: &Wearer) -> Piece {
    let mut out = Piece::default();
    if cover::whole(w) {
        return out;
    }
    let scalp = Scalp::new(w.form);
    let hood = w.style(Part::Headwear) == hats::HOOD;
    let lay = Lay::new(w, &scalp);
    match w.style(Part::Hair) {
        LONG if !hood => fall(w, &scalp, &lay, &mut out),
        PONYTAIL if !hood => tail(w, &lay, &mut out),
        BRAIDS if !hood => braids(w, &scalp, &lay, &mut out),
        _ => return out,
    }
    tucked(w, &scalp, out)
}

/// The locks of the hair in `look` that swing, if there are any.
pub(in crate::character) fn locks(look: &Look) -> Option<Locks> {
    let look = look.sanitized().drawn();
    let feel = |stiff, [bend, fold]: [f64; 2], calm, air, apart, back| Feel {
        limp: false,
        stiff,
        bend,
        fold,
        calm,
        air,
        apart,
        back,
    };
    let feel = match look.part(Part::Hair).style {
        LONG => feel([110., 14.], [160., 0.50], 2.6, 0.60, 1.25, true),
        PONYTAIL => feel([130., 14.], [220., 0.50], 2.2, 0.70, 1.3, true),
        BRAIDS => Feel {
            limp: true,
            ..feel([40., 10.], [160., 0.75], 3.0, 0.75, 9., true)
        },
        BOB => feel([260., 110.], [200., 0.45], 5., 0.70, 1.3, false),
        LOCS => feel([110., 36.], [240., 0.45], 3.4, 0.80, 1.5, false),
        // Each springs back.
        CURLS => feel([420., 260.], [200., 0.45], 6., 0.70, 1.3, false),
        _ => return None,
    };
    let ski = SkiShape::preset(SkiPreset::default());
    let w = Wearer {
        form: &Form::of(look.body, look.features(), look.sculpt),
        detail: Detail::Near,
        skeleton: &Skeleton::fitted([ski.tail(), ski.tip()], look.body),
        ski: &ski,
        coat: &OnceLock::new(),
        styles: look.parts.map(|choice| choice.style),
        needs: HANGING,
    };
    let lay = Lay::new(&w, &Scalp::new(w.form)).0;
    let sized = |line: Vec<Vec3>| {
        let line = line.into_iter();
        line.map(|p| w.form.sized_head(head::at(p))).collect()
    };
    (!lay.is_empty()).then(|| Locks {
        locks: lay.into_iter().map(sized).collect(),
        feel,
        pack: pack::worn(&w),
        hood: w.coat().folded_hood(w.form),
    })
}

/// How much a strap finds under it, mm. Hair gives way.
pub fn thick(w: &Wearer) -> f32 {
    match w.style(Part::Hair) {
        _ if cover::whole(w) => 3.,
        CURLS => 15.,
        // Over the locks, or it shows here and there between them.
        BOB | LONG | LOCS => 18.,
        BRAIDS => 12.,
        // Without hair it still goes over the ears.
        _ => 5.,
    }
}

/// Under a hat, if there is one.
fn tucked(w: &Wearer, scalp: &Scalp, mut hair: Piece) -> Piece {
    if hats::worn(w) {
        let hat = w.style(Part::Headwear);
        let inside = |p: Vec3| hats::lining(hat, p);
        hair.under(&inside, &|p| hats::bare(hat, p));
        hats::deeper(w, &mut hair);
        // Below the edge it comes out little by little.
        for c in &mut hair.corners {
            let past = hats::bare(hat, c.p);
            if (0.004..0.032).contains(&past) {
                let (d, n, _) = slope(&inside, c.p, 0.002);
                let most = mix(-0.002, 0.014, (past - 0.004) / 0.028);
                c.p -= n * (d - most).max(0.);
            }
            // Not into the head, or its skin shows through.
            let q = (c.p - head::at(Vec3::ZERO)) * 1000.;
            if past > 0. && c.trim < 0. && q.y > 20. {
                let (on, n) = scalp.on(q);
                c.p += n * (3.2 - (q - on).dot(n)).clamp(0., 12.) * 0.001;
            }
        }
    }
    if hats::padded(w) {
        // Flat under the pads over the ears. It comes out behind and below them.
        for c in &mut hair.corners {
            let q = (c.p - head::at(Vec3::ZERO)) * 1000.;
            let a = around(q);
            let under = step(54., 62., a) * step(122., 112., a) * step(-12., 18., q.y);
            if under > 0. && q.y < 90. {
                let (on, n) = scalp.on(q);
                c.p -= n * ((q - on).dot(n) - 1.5).max(0.) * under * 0.001;
            }
        }
    }
    if !face::free(w) {
        // Out over a buff, each layer still over the one below.
        let cover = |p: Vec3| cover::away(w, p);
        for c in &mut hair.corners {
            let (d, n, _) = slope(&cover, c.p, 0.002);
            let a = around((c.p - head::at(Vec3::ZERO)) * 1000.);
            let pad = f32::from(hats::padded(w)) * step(54., 62., a) * step(122., 112., a);
            let out = step(0.014, -0.002, d) * step(1.735, 1.71, c.p.y) * (1. - pad);
            c.p += n * 0.008 * out;
        }
    }
    hair.sized_head(w.form)
}

/// A place on the head by its angle from the face to the left, degrees, and its height.
fn spot(scalp: &Scalp, a: f32, y: f32) -> Vec3 {
    let (s, c) = a.to_radians().sin_cos();
    let q = scalp
        .on(MIDDLE + Vec3::new(s * 80., y - MIDDLE.y, c * 90.))
        .0;
    Vec3::new(q.x, y.min(q.y + 20.), q.z)
}

/// Short at the sides and behind, longer on top and swept back and to the side.
fn short(w: &Wearer, scalp: &Scalp, out: &mut Piece) {
    let fine = detail(w) == Detail::Close;
    *out = cap(
        w,
        scalp,
        &Cut {
            from: CROWN,
            thick: &|p| mix(4.5, 14., step(112., 168., p.y)),
            rise: 16.,
            furrow: 0.6,
            bunches: 17.,
            fade: 5.,
            grid: None,
        },
    );
    if !w.detail.small() {
        return;
    }
    let (parts, sides) = if fine { (7, 5) } else { (4, 4) };
    let mut seed = 0;
    // Sides and back: short, down and backward.
    let rows = [(72., 7, 126.), (112., 9, 60.), (140., 9, 52.)];
    // The upper ones do not come out of a hat.
    let rows: &[_] = if hats::worn(w) {
        &[(72., 5, 128.)]
    } else {
        &rows
    };
    for &(y, many, from) in rows {
        for i in 0..many {
            for side in [1., -1.] {
                seed += 1;
                let own = |k: u32| hash(seed * 7 + k) - 0.5;
                let a = mix(from, 178., (i as f32 + 0.5 + 0.7 * own(1)) / many as f32) * side;
                // Each a little askew, and no two as long.
                let askew = Vec3::X * 0.7 * own(6) * step(120., 170., a.abs());
                let down = |p: Vec3, _: f32| {
                    let back = 0.55 * step(-60., 20., p.z) + 0.5 * own(5);
                    askew + Vec3::new(0., -1., -back * step(-90., -40., p.z))
                };
                let bunch = Bunch {
                    from: spot(scalp, a, y + 20. * own(2)),
                    end: -99.,
                    long: 54. + 34. * own(3),
                    half: 10.5 + 7. * own(4),
                    lift: [1., 4.2, 1.6],
                    way: &down,
                    falls: -100.,
                    blunt: 0.,
                };
                leaf(&bunch.stops(scalp, sides), 0.30, seed, fine, &|_| HEAD, out);
            }
        }
    }
    if hats::worn(w) {
        return;
    }
    // The top: from the crown ahead and over to the left, the farthest back on top.
    let over = |p: Vec3, _: f32| {
        let from = p - CROWN;
        let ahead = Vec3::new(from.x * 0.6, 0., from.z.max(20.)).normalize();
        ahead + Vec3::new(0.35 + 0.5 * step(20., 85., p.z), -0.1, 0.)
    };
    for (z, many, wide) in [(44., 7, 50.), (22., 8, 56.), (0., 8, 58.), (-26., 7, 52.)] {
        for i in 0..many {
            seed += 1;
            let own = |k: u32| hash(seed * 7 + k) - 0.5;
            let x = mix(
                -wide,
                wide * 0.8,
                (i as f32 + 0.5 + 0.6 * own(1)) / many as f32,
            );
            let from = scalp.on(Vec3::new(x, 175., z + 12. * own(2))).0;
            // Flat at the temples, where it meets the sides.
            let high = (14.5 + 4.5 * own(3)) * mix(1., 0.6, step(34., 58., x.abs()));
            let bunch = Bunch {
                from,
                end: 138. + 14. * own(6),
                long: 74. + 22. * own(4),
                half: 11. + 4. * own(5),
                // The fringe lies down on the forehead.
                lift: [7., high, high * mix(0.7, 0.3, step(10., 40., z))],
                way: &over,
                falls: -100.,
                blunt: 0.,
            };
            leaf(&bunch.stops(scalp, parts), 0.24, seed, fine, &|_| HEAD, out);
        }
    }
}

/// The place where hair is parted, a little to the left, from the hairline to the crown.
const PART: Vec3 = Vec3::new(14., 188., 6.);

/// Which way parted hair goes from there: to the sides in front, back and down behind.
fn aside(p: Vec3, side: f32, back: f32) -> Vec3 {
    let out = step(24., 66., p.x.abs());
    let ahead = step(-70., 0., p.z);
    let over = Vec3::new(
        side * mix(1., 0.1, out),
        mix(-0.1, -1.3, out),
        -0.30 - back * out,
    );
    let behind = Vec3::new(p.x * 0.010, -1., -0.6 * step(120., 180., p.y));
    behind.lerp(over, ahead)
}

/// Down the back of the head from the crown, a little apart: which way at `p`, `a` rad
/// from the face to the left.
fn downward(p: Vec3, a: f32) -> Vec3 {
    let wide = 2.2 * step(120., 184., p.y);
    Vec3::new(a.sin() * wide, -1., a.cos() * wide)
}

/// The hair on a head that is parted: down to the jaw for a bob, behind the ears where the
/// rest hangs behind.
fn parted(w: &Wearer, scalp: &Scalp, lay: &Lay, out: &mut Piece) {
    let fine = detail(w) == Detail::Close;
    let bob = w.style(Part::Hair) == BOB;
    *out = cap(
        w,
        scalp,
        &Cut {
            from: PART,
            thick: &|_| 9.,
            rise: 12.,
            furrow: 0.8,
            bunches: 15.,
            fade: 5.,
            grid: None,
        },
    );
    let whole = out.corners.len();
    if bob {
        curtain(detail(w), scalp, lay, out);
    }
    let (parts, share) = match detail(w) {
        Detail::Close => (8, 1.),
        // The ends are all that a hat leaves to see.
        Detail::Near if hats::worn(w) => (6, 0.8),
        Detail::Near => (7, 1.),
        Detail::Middle => (5, 0.6),
        Detail::Far => {
            free(&mut out.corners[whole..], 62.);
            return;
        }
    };
    let mut seed = 500;
    // Under layers first: from half way up, then from the parting.
    for (row, many) in [(0, if bob { 9 } else { 5 }), (1, 8)] {
        let many = (many as f32 * share) as u32;
        for i in 0..many {
            for side in [1., -1.] {
                seed += 1;
                let own = |k: u32| hash(seed * 7 + k) - 0.5;
                let t = (i as f32 + 0.5 + 0.5 * own(1)) / many as f32;
                let from = if row == 0 {
                    let last = if bob { 176. } else { 124. };
                    spot(scalp, mix(62., last, t) * side, mix(128., 116., t))
                } else {
                    // Along the parting to the crown.
                    let z = mix(82., -44., t);
                    let x = PART.x * step(-70., 40., z) + side * 1.5;
                    scalp.on(Vec3::new(x, 200., z)).0
                };
                let end = if bob {
                    // Longer in front.
                    mix(-16., -4., t) + 12. * own(2)
                } else {
                    // Away behind the ear, each as long as it likes.
                    mix(30., -40., t) + 40. * own(2)
                };
                let back = if bob { 0.12 } else { 0.75 };
                let way = |p: Vec3, _: f32| {
                    if p.y > 74. {
                        return aside(p, side, back);
                    }
                    // In a little at the ends.
                    let q = Vec3::new(p.x, 0., p.z + 10.).normalize_or(Vec3::ZERO);
                    Vec3::NEG_Y - q * 0.14 - Vec3::Z * mix(0.55, 0.012, f32::from(bob))
                };
                let bunch = Bunch {
                    from,
                    end,
                    long: 400.,
                    half: if row == 0 { 15. } else { 18. } + 4. * own(4),
                    lift: if row == 0 {
                        [6., 13., 12.]
                    } else {
                        [6., if bob { 14. } else { 12. } + 3. * own(5), 13.]
                    },
                    way: &way,
                    falls: 74.,
                    blunt: if bob { 0.7 } else { 0.35 },
                };
                let stops = bunch.stops(scalp, parts);
                leaf(&stops, 0.24, seed, fine, &|p| lay.hold(p), out);
            }
        }
    }
    if bob {
        // Over the back from the crown, the one in the middle on top of the others.
        let many = if w.detail == Detail::Middle { 5 } else { 9 };
        for i in 0..many {
            seed += 1;
            let own = |k: u32| hash(seed * 7 + k) - 0.5;
            let side = if i % 2 == 0 { 1. } else { -1. };
            let u = side * (1. - (i as f32 + 0.4 * own(1)) / (many - 1) as f32);
            let a = PI + 1.15 * u;
            let from = CROWN + Vec3::new(a.sin(), 0., a.cos()) * 14.;
            let way = |p: Vec3, _: f32| {
                if p.y > 74. {
                    return downward(p, a);
                }
                let q = Vec3::new(p.x, 0., p.z + 10.).normalize_or(Vec3::ZERO);
                Vec3::NEG_Y - q * 0.14
            };
            let bunch = Bunch {
                from: scalp.on(from).0,
                end: -5. + 13. * own(2),
                long: 400.,
                half: 19. + 5. * own(4),
                lift: [8., 15. + 3. * own(5), 13.],
                way: &way,
                falls: 74.,
                blunt: 0.7,
            };
            leaf(
                &bunch.stops(scalp, parts),
                0.24,
                seed,
                fine,
                &|p| lay.hold(p),
                out,
            );
        }
    }
    free(&mut out.corners[whole..], 66.);
}

/// The inner layer of hair that is cut at the jaw, so that one does not look through it.
fn curtain(detail: Detail, scalp: &Scalp, lay: &Lay, out: &mut Piece) {
    let (cols, rows) = match detail {
        Detail::Close => (30, 6),
        Detail::Near => (18, 4),
        _ => (14, 3),
    };
    for inside in [false, true] {
        let base = out.corners.len() as u32;
        for r in 0..=rows {
            for k in 0..=cols {
                let a = mix(74., 286., k as f32 / cols as f32);
                let t = r as f32 / rows as f32;
                let y = mix(108., 2. - 10. * step(110., 80., a.min(360. - a)), t);
                let (on, n) = scalp.on(spot(scalp, a, y.max(70.)));
                let flat = Vec3::new(n.x, 0., n.z).normalize_or(n);
                let q = Vec3::new(on.x, y, on.z)
                    + flat * (if inside { 2. } else { 8. } - 9. * step(40., -10., y));
                let mut c = hair(q, if inside { -flat } else { flat });
                c.hold = lay.hold(q);
                c.cloth = Vec2::new(a.to_radians() * 0.09, y * 0.001);
                c.open = if inside { 0.25 } else { 0.7 };
                out.push(c);
            }
        }
        let n = cols as u32 + 1;
        for r in 0..rows as u32 {
            for k in 0..n - 1 {
                let (a, b) = (base + r * n + k, base + (r + 1) * n + k);
                let (one, two) = ([a, b, b + 1], [a, b + 1, a + 1]);
                let turned = |[a, b, c]: [u32; 3]| if inside { [a, c, b] } else { [a, b, c] };
                out.tris.extend([turned(one), turned(two)]);
            }
        }
    }
}

/// Hair that is combed back to a band, or from a parting down to two plaits: a cap with
/// broad locks on it that run together where they are tied, and a few that got away.
fn combed(w: &Wearer, scalp: &Scalp, out: &mut Piece) {
    let braids = w.style(Part::Hair) == BRAIDS;
    let tie = tied(w);
    let from = if braids { PART } else { tie };
    // Fuller over the forehead.
    let full = |p: Vec3| {
        mix(5., 7.5, step(120., 170., p.y)) + 5. * bump((p.y - 168.) / 34.) * step(10., 70., p.z)
    };
    *out = cap(
        w,
        scalp,
        &Cut {
            from,
            // A little under the locks.
            thick: &|p| full(p) - if braids { 1.5 } else { 2. },
            rise: 18.,
            furrow: if braids { 0.9 } else { 1.3 },
            bunches: 13.,
            fade: 8.,
            grid: None,
        },
    );
    if !w.detail.small() {
        return;
    }
    let fine = detail(w) == Detail::Close;
    let parts = if fine { 7 } else { 5 };
    let hat = hats::worn(w);
    let mut seed = 1300;
    // From one place on the skin to another over a third, so high over the rest of the hair.
    let mut lock = |stops: [Vec3; 3], half: [f32; 3], lift: [f32; 3], seed: u32| {
        let line: Vec<(Vec3, Vec3, f32)> = (0..=parts)
            .map(|i| {
                let t = i as f32 / parts as f32;
                let at = |v: [f32; 3]| mix(mix(v[0], v[1], t), mix(v[1], v[2], t), t);
                let [a, b, c] = stops.map(|p| p - MIDDLE);
                let (p, n) = scalp.on(MIDDLE + a.lerp(b, t).lerp(b.lerp(c, t), t));
                (p + n * (full(p) + at(lift)), n, at(half))
            })
            .collect();
        let first = out.corners.len();
        leaf(&line, 0.20, seed, fine, &|_| HEAD, out);
        // They begin in the hair at the forehead and not in the dark.
        for c in &mut out.corners[first..] {
            c.open = mix(c.open, 1., 0.5);
        }
    };
    // Where the hair leaves the forehead and the temples, by the angle from the face.
    let foot = |a: f32, in_: f32| {
        let y = line(a.abs(), w.form.woman) + in_;
        spot(scalp, a, y)
    };
    for side in [1., -1.] {
        // A hat covers all but the lowest. Without one the strands of a ponytail run through
        // from the forehead to the band, and locks on it would break them.
        let many = match (hat, braids) {
            (true, _) => 3,
            (_, true) => 8,
            _ => 0,
        };
        for i in 0..many {
            seed += 1;
            let own = |k: u32| hash(seed * 7 + k) - 0.5;
            let t = (i as f32 + 0.5 + 0.4 * own(1)) / many as f32;
            let (stops, half) = if braids {
                // From the parting to behind the ear.
                let z = mix(80., -84., t);
                let x = PART.x * step(-84., 40., z) + side * 3.;
                let top = scalp
                    .on(Vec3::new(x, 200. - 60. * step(-40., -110., z), z))
                    .0;
                let end = spot(scalp, 141. * side, 44.) + Vec3::Y * 8. * own(2);
                let over = spot(scalp, mix(62., 158., t) * side, mix(140., 104., t));
                ([top, over, end], [10., 23., 8.])
            } else {
                let a = mix(4., 78., t) * side;
                // Farther up the hairs come from the front, over the top of the head.
                let (a, up) = if hat {
                    (mix(74., 118., t) * side, 8.)
                } else {
                    (a, 6.)
                };
                let start = foot(a, up);
                let over = (start + tie) * 0.5 + Vec3::new(start.x * 0.35, mix(70., 8., t), 0.);
                (
                    [start, over, tie + Vec3::new(side * 5., 0., 0.)],
                    [5., 29., 9.],
                )
            };
            let half = half.map(|h| h * (1. + 0.4 * own(4)));
            lock(stops, half, [-3.5, 5. + 2.5 * own(3), 2.], seed);
        }
        // Up from the neck.
        for k in 0..if braids || hat { 0 } else { 3 } {
            seed += 1;
            let own = |k: u32| hash(seed * 7 + k) - 0.5;
            let a = [122., 146., 170.][k] * side;
            let start = foot(a, 7.);
            let over = (start + tie) * 0.5 + Vec3::new(start.x * 0.3, -6., 0.);
            let lift = 8. + 4. * own(3);
            lock(
                [start, over, tie + Vec3::new(side * 5., -4., 0.)],
                [9., 17., 7.],
                [-5., lift, 1.],
                seed,
            );
        }
        // Loose ones before the ears.
        for k in 0..2 {
            seed += 1;
            let own = |k: u32| hash(seed * 7 + k) - 0.5;
            let a = (64. + 5. * k as f32) * side;
            let start = spot(scalp, a - 2. * side, 122. - 16. * k as f32);
            let mid = spot(scalp, a + 2. * side, 74.);
            let end = spot(scalp, a - 6. * side, 34. + 16. * own(1));
            lock([start, mid, end], [0.8, 4.4, 0.3], [-4., 1., -1.], seed);
        }
    }
    if braids && !hat {
        // The parting: skin between the hairs, as wide as a finger is not.
        let line: Vec<(Vec3, Vec3, f32)> = (0..=12)
            .map(|i| {
                let z = mix(92., -70., i as f32 / 12.);
                let x = PART.x * step(-84., 40., z);
                let y = 200. - 60. * step(-40., -110., z) - 34. * step(56., 92., z);
                let (p, n) = scalp.on(Vec3::new(x, y, z));
                (p + n * (full(p) + 1.2), n, 1.7)
            })
            .collect();
        let first = out.corners.len();
        leaf(&line, 0.05, 7, false, &|_| HEAD, out);
        for c in &mut out.corners[first..] {
            (c.trim, c.open) = (0.006, 0.74);
        }
    }
}

/// Curls: a full head of round clumps that lie against each other, with the strands wound
/// in each, and ringlets where it ends: over the forehead, the ears and the neck.
fn curls(w: &Wearer, scalp: &Scalp, lay: &Lay, out: &mut Piece) {
    let hat = hats::worn(w);
    let detail = detail(w);
    // Farther off they are larger.
    let (many, high) = match detail {
        Detail::Close => (150, 11.),
        Detail::Near => (120, 11.),
        Detail::Middle => (70, 10.),
        Detail::Far => (0, 0.),
    };
    let wide = 95. * (4. * PI * 0.81 / many.max(1) as f32).sqrt() * 0.66;
    let clumps: Vec<(Vec3, Vec3, f32)> = (0..many)
        .map(|i| {
            // Evenly over the head from the top down.
            let own = |k: u32| hash(i * 11 + k) - 0.5;
            let up = mix(1., -0.62, (i as f32 + 0.5) / many as f32);
            let turn = i as f32 * 2.399_963 + 0.22 * own(1);
            let flat = (1. - up * up).sqrt();
            let way = Vec3::new(turn.sin() * flat, up, turn.cos() * flat);
            let (on, n) = scalp.on(MIDDLE + way);
            (on, n, 4. * own(2))
        })
        .collect();
    // The clump at a place on the skin: its number, how far its middle is and how much
    // higher it is there than between them.
    let clump = |on: Vec3| {
        let far = |c: &(Vec3, Vec3, f32)| c.0.distance_squared(on);
        let near = (0..clumps.len()).min_by(|&a, &b| far(&clumps[a]).total_cmp(&far(&clumps[b])));
        near.map(|i| {
            let d = far(&clumps[i]).sqrt() / wide;
            (i, d, (high + clumps[i].2) * (1. - d * d).max(0.))
        })
    };
    let full = match (detail, hat) {
        (Detail::Far, _) => 18.,
        (_, true) => 5.,
        _ => 10.,
    };
    let thick = |on: Vec3| full + clump(on).map_or(0., |c| c.2);
    *out = cap(
        w,
        scalp,
        &Cut {
            from: CROWN,
            thick: &thick,
            rise: 13.,
            furrow: 0.,
            bunches: 0.,
            fade: 5.,
            grid: match detail {
                Detail::Close => Some((66, 18)),
                // Only its edge is seen under a hat.
                Detail::Near if hat => Some((50, 11)),
                Detail::Near => Some((58, 17)),
                Detail::Middle => Some((38, 12)),
                Detail::Far => None,
            },
        },
    );
    for c in &mut out.corners {
        let on = scalp.on((c.p - head::at(Vec3::ZERO)) * 1000.).0;
        let Some((i, d, _)) = clump(on) else { break };
        let (middle, n, _) = clumps[i];
        let off = on - middle;
        let side = n.any_orthonormal_vector();
        let turn = off.dot(side).atan2(off.dot(n.cross(side)));
        // As steep as the clump is there.
        let deep = step(0., 10., c.trim * -1000.);
        let slope = 2. * high * d / wide * f32::from(d < 1.) * deep;
        c.n = (c.n + off.normalize_or_zero() * slope * 0.8).normalize();
        c.open = mix(1., 0.34, d.min(1.2).powi(2)) * mix(0.86, 1., hash(i as u32 * 5));
        // Wound in: the strands go around the middle and slowly out.
        c.cloth = Vec2::new(d * wide * 0.8 + turn * 1.6 + i as f32 * 9., turn * 7.) * 0.001;
    }
    let (parts, cols, turns, fat) = match detail {
        Detail::Close => (7, 5, 1.05, 1.),
        Detail::Near if hat => (6, 3, 0.9, 1.1),
        Detail::Near => (7, 3, 0.95, 1.1),
        Detail::Middle => (4, 3, 0.6, 1.6),
        Detail::Far => return,
    };
    let first = out.corners.len();
    // Angle from the face, height and length: the forehead, before and over the ears, and
    // two rows down to the collar.
    let few = detail == Detail::Middle;
    let mut starts = vec![];
    for i in 0..if hat { 0 } else { 8 } {
        starts.push((
            mix(-44., 44., i as f32 / 7.),
            158. - 6. * (i % 2) as f32,
            24.,
        ));
    }
    for i in 0..if few { 6 } else { 10 } {
        let t = i as f32 / if few { 5. } else { 9. };
        for side in [1., -1.] {
            let y = curve(&[(0., 104.), (0.25, 98.), (0.6, 62.), (1., 40.)], t);
            starts.push((mix(66., 174., t) * side, y, 50.));
            if !few && i % (if hat { 4 } else { 2 }) == 1 {
                starts.push((mix(66., 174., t) * side, y - 24., 52.));
            }
        }
    }
    // Not through the pads of a helmet.
    let from = if hats::padded(w) { 116. } else { 0. };
    starts.retain(|s| s.0.abs() >= from);
    for (i, &(a, y, long)) in starts.iter().enumerate() {
        let own = |k: u32| hash(i as u32 * 13 + 1700 + k) - 0.5;
        let front = a.abs() < 60.;
        let start = spot(scalp, a + 9. * own(1), y + 9. * own(2));
        let long = long * (1. + 0.5 * own(3));
        let hand = if own(4) > 0. { 1. } else { -1. };
        let r = (6.6 + 2.4 * own(5)) * fat;
        let line: Vec<(Vec3, f32)> = (0..=parts)
            .map(|k| {
                let t = k as f32 / parts as f32;
                // Down over the skin, on the forehead to the side.
                let lean = if front {
                    0.7 * a.signum() + own(6)
                } else {
                    0.5 * own(6)
                };
                let down = start + Vec3::new(lean, -1., 0.) * long * t;
                let (on, n) = scalp.on(Vec3::new(down.x, down.y.max(-8.), down.z));
                let on = Vec3::new(on.x, down.y.min(on.y + 9.), on.z);
                let side = n.cross(Vec3::Y).normalize_or(Vec3::X);
                let (s, c) = (hand * t * turns * TAU + own(7) * 6.).sin_cos();
                // It comes out of the hair, winds, and runs out to a point.
                let round = r * mix(0.5, 1.1, step(0., 0.3, t)) * mix(1., 0.6, t);
                let rise = mix(
                    -5.,
                    if front { 5. } else { 8. } + r * 0.8,
                    step(0., 0.28, t),
                );
                let p = on + n * (rise + c * round * 0.8) + side * s * round;
                let end = mix(0.7, 1., step(0., 0.3, t)) * (1. - t.powi(3)).max(0.06).sqrt();
                (head::at(p), r * 0.95 * end * 0.001)
            })
            .collect();
        out.cord(&line, cols, |p, n, at| {
            let q = (p - head::at(Vec3::ZERO)) * 1000.;
            let mut c = Corner::new(p, n, Slot::Hair, lay.hold(q));
            c.cloth = Vec2::new(at.x + own(8), at.y * 0.5);
            let away = scalp.on(q).1;
            c.open = mix(0.42, 1., step(-0.7, 0.7, n.dot(away)));
            c.snow = 0.4;
            c.trim = -0.02;
            c
        });
    }
    free(&mut out.corners[first..], 50.);
}

/// Locs down to the jaw and the neck, from a parting.
fn locs(w: &Wearer, scalp: &Scalp, lay: &Lay, out: &mut Piece) {
    *out = cap(
        w,
        scalp,
        &Cut {
            from: PART,
            thick: &|_| 5.,
            rise: 12.,
            furrow: 1.6,
            bunches: 17.,
            fade: 5.,
            grid: None,
        },
    );
    let (many, parts, cols, fat) = match detail(w) {
        Detail::Close => (10, 7, 4, 1.2),
        Detail::Near => (9, 5, 3, 1.5),
        Detail::Middle => (6, 4, 3, 1.8),
        Detail::Far => (4, 3, 3, 2.8),
    };
    let hat = w.style(Part::Headwear);
    let mut seed = 900;
    // The upper ones do not come out of a hat. The last go down the back from the crown.
    for row in 0..if hats::worn(w) { 2 } else { 4 } {
        let many = if row == 3 {
            if detail(w) == Detail::Far { 2 } else { 4 }
        } else {
            // Of the lowest one sees the ends.
            many - u32::from(hats::worn(w) || row == 0)
        };
        for i in 0..many {
            for side in [1., -1.] {
                seed += 1;
                let own = |k: u32| hash(seed * 7 + k) - 0.5;
                let t = (i as f32 + 0.5 + 0.3 * own(1)) / many as f32;
                let from = match row {
                    0 => spot(scalp, mix(66., 177., t) * side, 100.),
                    1 => spot(scalp, mix(54., 176., t) * side, 142.),
                    3 => {
                        let a = PI - side * (0.08 + 0.75 * t);
                        scalp.on(CROWN + Vec3::new(a.sin(), 0., a.cos()) * 12.).0
                    }
                    _ => {
                        let z = mix(80., -88., t);
                        let x = side * mix(5., 12., step(-30., -80., z));
                        let part = PART.x * step(-70., 40., z);
                        scalp
                            .on(Vec3::new(x + part, 200. - 60. * step(-40., -110., z), z))
                            .0
                    }
                };
                let end = -22. + 34. * own(2) - 12. * t;
                let from_middle = t;
                let way = |p: Vec3, t: f32| {
                    let sway = Vec3::new(own(3), 0., own(4)) * 0.5 * (t * 7. + own(5) * 6.).sin();
                    if p.y > 72. && row == 3 {
                        downward(p, PI - side * (0.06 + 0.62 * from_middle)) + sway * 0.6
                    } else if p.y > 72. {
                        aside(p, side, 0.45) + sway
                    } else {
                        Vec3::NEG_Y - Vec3::Z * 0.12 + sway * 0.4
                    }
                };
                let bunch = Bunch {
                    from,
                    end,
                    long: 400.,
                    half: 5.4 + 1.6 * own(6),
                    lift: [
                        2.,
                        [7., 12., 16., 17.][row] + 3. * own(7),
                        [6., 12., 17., 18.][row],
                    ],
                    way: &way,
                    falls: 72.,
                    blunt: 1.,
                };
                let stops = bunch.stops(scalp, parts);
                let last = stops.len() - 1;
                let path: Vec<(Vec3, f32)> = (stops.iter().enumerate())
                    .map(|(i, &(p, ..))| {
                        let bulge = 1. + 0.12 * (i as f32 * 2.3 + own(8) * 9.).sin();
                        let end = if i == last { 0.55 } else { 1. };
                        (head::at(p), bunch.half * fat * bulge * end * 0.001)
                    })
                    .collect();
                out.cord(&path, cols, |p, n, at| {
                    let q = (p - head::at(Vec3::ZERO)) * 1000.;
                    // Keep the band of hair under the goggle strap fixed,
                    // including the span between rings on a coarse cut.
                    let length = hats::bare(hat, p).min((36. - q.y) * 0.001).max(0.);
                    let mut c = Corner::new(
                        p,
                        n,
                        Slot::Hair,
                        HEAD.mix(lay.hold(q), step(0., 0.024, length)),
                    );
                    c.loose = length * 1.5;
                    // Wound: the strands run around it at a slant.
                    c.cloth = Vec2::new(at.x + at.y * 0.8 + own(9), at.y * 0.6);
                    c.open = mix(0.55, 1., step(-0.3, 0.7, n.dot((q - MIDDLE).normalize())));
                    c.second = (at.y * 1000. - bunch.long * 0.82) * 0.001;
                    c.snow = 0.4;
                    c
                });
            }
        }
    }
}

/// Where a place on the head, mm, is on the 1.80 m skier as the coat has it.
fn on_coat(form: &Form, p: Vec3) -> Vec3 {
    let q = form.sized_head(head::at(p));
    Vec3::new(q.x, q.y - 0.14, q.z) / form.scale + Vec3::Y * 0.14
}

/// Out along `way` until it lies `room` mm over the jacket and the hood on its back.
fn over_coat(w: &Wearer, mut p: Vec3, way: Vec3, room: f32) -> Vec3 {
    if p.y > 0. {
        return p;
    }
    for _ in 0..8 {
        let short = room - w.coat().back(on_coat(w.form, p)) * 1000.;
        if short < 0.5 {
            break;
        }
        p += way * short.min(30.);
    }
    p
}

/// A place on long hair behind the shoulders, mm, and the way out: `u` from the right ear
/// around the back to the left one, `v` from the head to the ends, `lift` mm above the rest.
fn behind(w: &Wearer, scalp: &Scalp, u: f32, v: f32, lift: f32) -> (Vec3, Vec3) {
    let short = pack::worn(w);
    let end = if short { -92. } else { -228. };
    let y = mix(104., end + 26. * u * u, v);
    let a = 180. + 84. * u;
    let (on, n) = scalp.on(spot(scalp, a, y.max(58.)));
    let n = Vec3::new(n.x, 0., n.z).normalize_or(n);
    let near = Vec3::new(on.x, y, on.z) + n * (mix(6., 13., step(100., 70., y)) + lift);
    // Flatter and farther back over the collar and the hood.
    let (s, c) = (-u * 1.25).sin_cos();
    let wide = curve(&[(-230., 76.), (-110., 94.), (-20., 93.), (60., 88.)], y) + lift * 0.4;
    let back = curve(
        &[
            (-230., -190.),
            (-120., -176.),
            (-60., -146.),
            (0., -120.),
            (60., -110.),
        ],
        y,
    );
    let (wide, back) = if short {
        let y = y.min(60.);
        (
            curve(&[(-92., 58.), (-30., 74.), (60., 88.)], y) + lift * 0.4,
            curve(&[(-92., -92.), (-30., -104.), (60., -110.)], y),
        )
    } else {
        (wide, back)
    };
    let free = Vec3::new(s * wide, y, back + (1. - c) * 62. - lift);
    let t = step(66., -20., y);
    let p = near.lerp(free, t);
    let out = n.lerp(Vec3::new(s * 0.8, 0.1, -c), t).normalize();
    // It lies on the hood, each layer on the one below.
    let way = Vec3::new(s * 0.5, 0.25, -c).normalize();
    let p = if short {
        p
    } else {
        over_coat(w, p, way, 21. + lift)
    };
    (p, out)
}

/// Long hair behind the shoulders: a sheet that leaves the back of the head, with locks on
/// it. It ends over a pack.
fn fall(w: &Wearer, scalp: &Scalp, lay: &Lay, out: &mut Piece) {
    let fine = detail(w) == Detail::Close;
    // A pack holds the hood against the neck, and the hair in it.
    let short = pack::worn(w);
    let hold = |p: Vec3| {
        let below = step(20., -75., p.y);
        let held = Hold::of(&[(Bone::Neck, 1. - below), (Bone::Spine3, below)]);
        if short {
            return HEAD.mix(held, step(45., -30., p.y));
        }
        lay.hold(p)
    };
    let sheet = |u: f32, v: f32, lift: f32| behind(w, scalp, u, v, lift);
    let (cols, rows) = match detail(w) {
        Detail::Close => (20, 11),
        Detail::Near => (14, 7),
        Detail::Middle => (8, 5),
        Detail::Far => (5, 4),
    };
    for inside in [false, true] {
        let base = out.corners.len() as u32;
        for r in 0..=rows {
            for k in 0..=cols {
                let (u, v) = (k as f32 / cols as f32 * 2. - 1., r as f32 / rows as f32);
                let wave = 2.5 * (u * 17. + v * 3.).sin() * step(0.1, 0.5, v);
                // Uneven locks on the inner side too, each as long as it likes.
                let own = |i: u32| 2. * hash(k as u32 * 5 + 760 + i) - 1.;
                let end = if inside { 0.80 + 0.07 * own(1) } else { 0.88 };
                let (p, n) = sheet(u, v * end, if inside { -9. + 2. * own(0) } else { wave });
                let across = Vec3::Y.cross(n) * 0.45 * own(2);
                let mut c = hair(p, if inside { (across - n).normalize() } else { n });
                c.hold = hold(p);
                c.cloth = Vec2::new(u * 0.12, p.y * 0.001);
                c.open = if inside { 0.48 + 0.12 * own(3) } else { 0.78 };
                c.second = if inside { -0.2 } else { (v - 0.72) * 0.15 };
                out.push(c);
            }
        }
        let n = cols as u32 + 1;
        for r in 0..rows as u32 {
            for k in 0..n - 1 {
                let (a, b) = (base + r * n + k, base + (r + 1) * n + k);
                for [a, b, c] in [[a, a + 1, b + 1], [a, b + 1, b]] {
                    out.tris.push(if inside { [a, c, b] } else { [a, b, c] });
                }
            }
        }
    }
    // Broad locks from the crown to their ends without a break.
    let (many, parts) = match detail(w) {
        Detail::Close => (17, 12),
        Detail::Near => (13, 9),
        Detail::Middle => (7, 6),
        Detail::Far => {
            free(&mut out.corners, 58.);
            return;
        }
    };
    for i in 0..many {
        let own = |k: u32| hash(i * 13 + 300 + k) - 0.5;
        // From the sides to the middle, which lies on top.
        let side = if i % 2 == 0 { 1. } else { -1. };
        let u = side * (1. - (i as f32 + 0.5 * own(1)) / (many - 1) as f32).clamp(0.02, 0.98);
        // They run together to a few ends, some long and some short.
        let group = (u * 3.2).round();
        let pair = hash(group as i32 as u32 ^ 0x51) - 0.5;
        let uneven = if short { 0.05 } else { 0.16 };
        let long = 0.96 + uneven * (pair + own(2));
        let top = Vec3::new(8. + 16. * u, 190., mix(-46., -16., u.abs()));
        let ear = spot(scalp, 180. + 84. * u, 104.);
        const HEADS: f32 = 0.30;
        let stops: Vec<(Vec3, Vec3, f32)> = (0..=parts)
            .map(|k| {
                let t = k as f32 / parts as f32;
                let (p, n) = if t < HEADS {
                    let f = t / HEADS;
                    let (on, n) =
                        scalp.on(top.lerp(ear, f) + Vec3::new(0., 40., -30.) * f * (1. - f));
                    (on + n * mix(8., 13., f), n)
                } else {
                    let v = (t - HEADS) / (1. - HEADS);
                    let bend = 0.10 * own(3) * (v * 5. + own(4) * 6.).sin() * v;
                    let to = (group / 3.2 - u) * 0.55 * v * v;
                    sheet(u + bend + to, v * long, 7. + 4. * own(5))
                };
                let half = (18. + 6. * own(6)) * step(-0.25, 0.3, t);
                // Full nearly to their ends.
                let from = if short { 0.88 } else { 0.70 };
                let tip = ((t - from) / (1.03 - from)).max(0.).powf(1.7);
                (p, n, half * (1. - tip).max(0.03))
            })
            .collect();
        leaf(&stops, 0.24, i + 300, fine, &hold, out);
    }
    free(&mut out.corners, 58.);
    if short {
        out.corners.iter_mut().for_each(|c| c.loose *= 0.3);
    }
}

/// How thick a ponytail is, `t` of the way from the band to its end, mm.
fn fat(w: &Wearer, t: f32) -> f32 {
    curve(
        &[
            (0., 11.),
            (0.06, 11.),
            (0.2, 18.),
            (0.4, 23.),
            (0.62, 20.),
            (0.85, 11.),
            (1., 2.),
        ],
        t,
    ) * if hats::worn(w) { 0.85 } else { 1. }
}

/// The middle of a ponytail, mm: `parts + 1` places from the band down, over the hood and
/// the pack.
fn spine(w: &Wearer, parts: usize) -> Vec<Vec3> {
    let tie = tied(w);
    let low = hats::worn(w);
    let long = if pack::worn(w) { 0.72 } else { 1. };
    let mut spine: Vec<Vec3> = if low {
        vec![
            tie + Vec3::new(0., 3., 9.),
            tie + Vec3::new(0., -2., -10.),
            tie + Vec3::new(1., -20., -30.),
            tie + Vec3::new(3., -62., -58.),
            tie + Vec3::new(5., -110., -76.),
            tie + Vec3::new(6., -152., -84.),
            tie + Vec3::new(5., -196., -88.),
        ]
    } else {
        vec![
            tie + Vec3::new(0., -2., 10.),
            tie + Vec3::new(0., 2., -13.),
            tie + Vec3::new(1., -9., -31.),
            tie + Vec3::new(3., -50., -46.),
            tie + Vec3::new(6., -114., -58.),
            tie + Vec3::new(7., -182., -68.),
            tie + Vec3::new(5., -262., -78.),
        ]
    };
    for p in &mut spine[2..] {
        *p = tie + (*p - tie) * Vec3::new(1., long, mix(1., long, 0.4));
    }
    let mut spine = path(&spine, parts + 1);
    for (i, p) in spine.iter_mut().enumerate() {
        let room = 4. + fat(w, i as f32 / parts as f32);
        *p = over_coat(w, *p, Vec3::new(0., 0.2, -1.).normalize(), room);
    }
    spine
}

/// A ponytail: it leaves the head at the band, a little upward, and falls of its own weight
/// as a bunch of locks that end one after the other. Under a hat it is tied at the nape.
fn tail(w: &Wearer, lay: &Lay, out: &mut Piece) {
    let fine = detail(w) == Detail::Close;
    let tie = tied(w);
    let parts = match w.detail {
        Detail::Close => 14,
        Detail::Near => 10,
        Detail::Middle => 6,
        Detail::Far => 4,
    };
    let spine = spine(w, parts);
    let hold = |p: Vec3| lay.hold(p);
    let cols = match w.detail {
        Detail::Close => 10,
        Detail::Near => 8,
        Detail::Middle => 6,
        Detail::Far => 4,
    };
    // The middle of it ends before the locks around it do.
    let inner = parts * 5 / 6;
    let core: Vec<(Vec3, f32)> = (spine[..=inner].iter().enumerate())
        .map(|(i, &p)| (head::at(p), fat(w, i as f32 / inner as f32) * 0.001))
        .collect();
    let mm = |p: Vec3| (p - head::at(Vec3::ZERO)) * 1000.;
    let whole = core
        .windows(2)
        .map(|w| w[0].0.distance(w[1].0))
        .sum::<f32>();
    out.cord(&core, cols, |p, n, at| {
        let mut c = Corner::new(p, n, Slot::Hair, hold(mm(p)));
        c.cloth = at;
        c.open = 0.75;
        c.second = at.y - whole * 0.86;
        c.snow = 0.4;
        c.loose = (at.y / 0.25 - 0.15).clamp(0., 1.);
        c
    });
    if !w.detail.small() {
        return;
    }
    // Locks around it that end one after the other, each a little apart from the rest.
    for k in 0..15u32 {
        let own = |i: u32| hash(k * 17 + 40 + i) - 0.5;
        let a = k as f32 * 2.399_963;
        let last = parts as f32 * mix(0.66, 1., ((k * 7 % 15) as f32 + 0.5 + own(1)) / 15.);
        let stops: Vec<(Vec3, Vec3, f32)> = (0..=8)
            .map(|i| {
                let t = i as f32 / 8.;
                let at = mix(1., last, t);
                let (j, f) = ((at as usize).min(parts - 1), at.fract());
                let f = if at as usize >= parts { 1. } else { f };
                let p = spine[j].lerp(spine[j + 1], f);
                let ahead = (spine[j + 1] - spine[j]).normalize();
                let side = ahead.cross(Vec3::X).normalize_or(Vec3::Z);
                let turn = a + 0.7 * t * own(2);
                let out = Vec3::X * turn.sin() + side * turn.cos();
                let open = mix(0.70, 1.0 + 0.5 * own(3), t) + 0.35 * t * t;
                let far = fat(w, at / parts as f32).max(5. * t) * open;
                let half = 10. * step(-0.2, 0.3, t) * (1. - ((t - 0.45) / 0.58).max(0.).powf(1.6));
                (p + out * far, out, half.max(0.3) * (1. + 0.5 * own(4)))
            })
            .collect();
        let first = out.corners.len();
        leaf(&stops, 0.35, k + 40, fine, &hold, out);
        let across = if fine { 5 } else { 3 };
        for (i, c) in out.corners[first..].iter_mut().enumerate() {
            let t = (i / across) as f32 / 8. * last / parts as f32;
            c.loose = (whole * 1.2 * t / 0.25 - 0.15).clamp(0., 1.);
        }
    }
    // The band.
    let way = (spine[1] - spine[0]).normalize();
    let ring: Vec<(Vec3, f32)> = [(-5., 11.), (-3.5, 14.), (3.5, 14.), (5.5, 11.)]
        .iter()
        .map(|&(z, r)| (head::at(tie + way * (z + 2.)), r * 0.001))
        .collect();
    out.cord(&ring, 12, |p, n, _| {
        let mut c = Corner::new(p, n, Slot::Strap, HEAD);
        c.open = 0.8;
        c
    });
}

/// Where a ponytail is tied.
fn tied(w: &Wearer) -> Vec3 {
    if hats::worn(w) { LOW_TIE } else { TIE }
}

/// The middle of a plait from behind the ear over the shoulder to the chest, mm: `rows + 1`
/// places.
fn plait(w: &Wearer, scalp: &Scalp, side: f32, rows: usize) -> Vec<Vec3> {
    let outside = |mut p: Vec3, room: f32| {
        for _ in 0..4 {
            let (d, n, _) = slope(&|p| w.coat().away(p), on_coat(w.form, p), 0.004);
            p += n * (room - d).max(0.) * 1000.;
        }
        p
    };
    let (root, n) = scalp.on(spot(scalp, 141., 42.));
    let stops = [
        root - n * 5.,
        Vec3::new(60., 4., -57.),
        Vec3::new(68., -26., -38.),
        Vec3::new(84., -64., 12.),
        Vec3::new(92., -112., 84.),
        Vec3::new(88., -180., 122.),
        Vec3::new(84., -250., 134.),
    ];
    let stops = stops.map(|p| {
        let p = p * Vec3::new(side, 1., 1.);
        if p.y < -40. { outside(p, 0.012) } else { p }
    });
    path(&stops, rows + 1)
}

/// Two plaits from behind the ears over the shoulders to the chest.
fn braids(w: &Wearer, scalp: &Scalp, lay: &Lay, out: &mut Piece) {
    let (rows, cols) = match detail(w) {
        Detail::Close => (34, 6),
        Detail::Near => (17, 3),
        Detail::Middle => (10, 4),
        Detail::Far => (5, 3),
    };
    for side in SIDES {
        let line = plait(w, scalp, side, rows);
        let hold = |p: Vec3| lay.hold(p);
        let strands = if w.detail.small() { 3 } else { 1 };
        for k in 0..strands {
            let own: Vec<(Vec3, f32)> = (0..=rows)
                .map(|i| {
                    let t = i as f32 / rows as f32;
                    let thin = mix(1., 0.72, t) * if i == rows { 0.5 } else { 1. };
                    if strands == 1 {
                        return (head::at(line[i]), 0.0115 * thin);
                    }
                    let ahead = line[(i + 1).min(rows)] - line[i.saturating_sub(1)];
                    let ahead = ahead.normalize();
                    // Away from the body, and across.
                    let out = Vec3::new(side * 0.5, 0.3, 0.8);
                    let across = ahead.cross(out).normalize();
                    let out = across.cross(ahead);
                    let turn = t * 25. + k as f32 * TAU / 3.;
                    let end = step(1.0, 0.90, t);
                    let off = across * turn.sin() * 6.8 + out * (2. * turn).sin() * 3.4;
                    (head::at(line[i] + off * thin * end), 0.0063 * thin)
                })
                .collect();
            out.cord(&own, cols, |p, n, at| {
                let q = (p - head::at(Vec3::ZERO)) * 1000.;
                let mut c = Corner::new(p, n, Slot::Hair, hold(q));
                c.cloth = at;
                c.second = at.y - 0.26;
                let i = (0..=rows).min_by(|&a, &b| {
                    line[a]
                        .distance_squared(q)
                        .total_cmp(&line[b].distance_squared(q))
                });
                let off = (q - line[i.unwrap_or(0)]).length();
                c.open = mix(0.45, 1., step(3., 11., off));
                c.snow = 0.4;
                c
            });
        }
        if w.detail.small() {
            // The band before the ends.
            let i = rows * 9 / 10;
            let way = (line[i] - line[i - 1]).normalize();
            let ring = [(-5., 6.), (-4., 8.6), (4., 8.6), (5., 6.)]
                .map(|(z, r)| (head::at(line[i] + way * z), r * 0.001));
            out.cord(&ring, 9, |p, n, _| {
                let q = (p - head::at(Vec3::ZERO)) * 1000.;
                Corner::new(p, n, Slot::Strap, hold(q))
            });
        }
    }
}
