//! Hair: a cap on the skull that ends in a soft hairline, bunches that lie on it in
//! layers, and tails that hang from the bones of the hair.

use super::body::{Form, Hold, SIDES};
use super::field::{bump, curve, hash, mix, noise, step};
use super::hats::{self, HEAD};
use super::head;
use super::material::{Material, Slot, Weave, shade};
use super::net::slope;
use super::scalp::{MIDDLE, Scalp, around};
use super::sew::{Corner, Piece, path};
use super::{Detail, Kind, Style, Wearer, cover, face, pack};
use crate::character::look::{Look, Part};
use crate::character::skeleton::Bone;
use glam::{Vec2, Vec3};
use std::f32::consts::{PI, TAU};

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
const HANGING: &[Part] = &[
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
    pieces: &[
        (&[Part::Hair, Part::Headwear, Part::Face], make),
        (HANGING, hanging),
    ],
    paint,
};

fn paint(look: &Look, _: &Form) -> Vec<(Slot, Material)> {
    let [main, ends, _] = look.part(Part::Hair).dyes.map(|d| d.linear());
    // The skin shows through at the hairline.
    vec![(
        Slot::Hair,
        Material::new(
            [main, ends, shade(face::skin_tone(look), 0.96)],
            Weave::Hair,
        )
        .gloss(0.25),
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
    man - 3. * woman * bump((at - 27.) / 22.) + 14. * woman * bump((at - 75.) / 13.)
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
                + 3. * (noise(Vec2::new(k as f32 * 1.7, 3.)) - 0.5);
            // Straight up from the hairline to the top of the head.
            let flat = Vec3::new(a.sin() * 80., y - MIDDLE.y, a.cos() * 90.);
            let foot = scalp.on(MIDDLE + flat).0;
            let foot = Vec3::new(foot.x, y, foot.z) - MIDDLE;
            let t = match r {
                0 => 0.,
                1 => 0.03,
                _ => mix(0.075, 0.97, (r - 2) as f32 / (rows - 2) as f32),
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
            let edge = if r == 0 { -3. } else { 0.5 };
            let far_off = if w.detail == Detail::Far { 3. } else { 0. };
            let thick = mix(edge, (cut.thick)(on) + far_off, deep) + cut.furrow * wave * deep;
            let mut c = hair(on + n * thick, n);
            c.cloth = Vec2::new(turn * 0.09, to.length() * 0.001);
            c.open = mix(0.8, 1., deep) * mix(1. - 0.12 * cut.furrow.min(3.), 1., 0.5 + 0.5 * wave);
            // The first few mm let the skin through.
            c.trim = (4. - far) * 0.001;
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

/// What the head and the bones of the hair hold of hair that hangs, by its height.
fn hang(p: Vec3) -> Hold {
    // Where each of them turns, and how far above and below it bends.
    const LINKS: [(Bone, f32, f32); 3] = [
        (Bone::Hair0, 40., 30.),
        (Bone::Hair1, -50., 42.),
        (Bone::Hair2, -150., 46.),
    ];
    let mut share = [(Bone::Head, 1.); 4];
    for (i, (bone, y, bend)) in LINKS.into_iter().enumerate() {
        let below = step(y + bend, y - bend, p.y);
        share[i].1 *= 1. - below;
        share[i + 1] = (bone, below);
    }
    // Only what is behind the ears swings with them.
    HEAD.mix(Hold::of(&share), step(-5., -60., p.z))
}

fn make(w: &Wearer) -> Piece {
    if cover::whole(w) {
        return Piece::default();
    }
    let scalp = Scalp::new(w.form);
    let mut out = Piece::default();
    let close = |thick| Cut {
        from: CROWN,
        thick,
        rise: 8.,
        furrow: 0.,
        bunches: 0.,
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
        PONYTAIL | BRAIDS => {
            // Back to the band, or down to both sides.
            let from = if w.style(Part::Hair) == PONYTAIL {
                tied(w)
            } else {
                PART
            };
            out = cap(
                w,
                &scalp,
                &Cut {
                    from,
                    thick: &|p| mix(5., 7.5, step(120., 170., p.y)),
                    rise: 14.,
                    furrow: 0.9,
                    bunches: 13.,
                },
            );
        }
        BOB | LONG => parted(w, &scalp, &mut out),
        CURLS => curls(w, &scalp, &mut out),
        LOCS => locs(w, &scalp, &mut out),
        _ => short(w, &scalp, &mut out),
    }
    tucked(w, out)
}

/// What goes down behind the shoulders or over them.
fn hanging(w: &Wearer) -> Piece {
    let mut out = Piece::default();
    if cover::whole(w) {
        return out;
    }
    match w.style(Part::Hair) {
        LONG => fall(w, &mut out),
        PONYTAIL => tail(w, &mut out),
        BRAIDS => braids(w, &mut out),
        _ => return out,
    }
    tucked(w, out)
}

/// How much a strap finds under it, mm. Hair gives way.
pub fn thick(w: &Wearer) -> f32 {
    match w.style(Part::Hair) {
        _ if cover::whole(w) => 3.,
        SHAVED | BALD => 1.,
        CURLS => 11.,
        BOB | LONG | LOCS => 8.,
        _ => 5.,
    }
}

/// Under a hat, if there is one.
fn tucked(w: &Wearer, mut hair: Piece) -> Piece {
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
        }
    }
    if !face::free(w) {
        // Out over a buff, each layer still over the one below.
        let cover = |p: Vec3| cover::away(w, p);
        for c in &mut hair.corners {
            let (d, n, _) = slope(&cover, c.p, 0.002);
            c.p += n * 0.008 * step(0.014, -0.002, d) * step(1.735, 1.71, c.p.y);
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
            thick: &|p| mix(4.5, 13., step(112., 168., p.y)),
            rise: 16.,
            furrow: 0.6,
            bunches: 17.,
        },
    );
    if !w.detail.small() {
        return;
    }
    let (parts, sides) = if fine { (7, 5) } else { (4, 4) };
    let mut seed = 0;
    // Sides and back: short, down and backward.
    let down = |p: Vec3, _: f32| Vec3::new(0., -1., -0.55 * step(-60., 20., p.z));
    let rows = [(72., 7, 126.), (112., 10, 60.), (140., 10, 52.)];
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
                let bunch = Bunch {
                    from: spot(scalp, a, y + 12. * own(2)),
                    end: -99.,
                    long: 52. + 14. * own(3),
                    half: 11. + 3. * own(4),
                    lift: [1., 5., 2.6],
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
            let high = (16. + 7. * own(3)) * mix(1., 0.6, step(34., 58., x.abs()));
            let bunch = Bunch {
                from,
                end: 138. + 14. * own(6),
                long: 74. + 22. * own(4),
                half: 11. + 4. * own(5),
                lift: [7., high, high * 0.7],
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

/// The hair on a head that is parted: down to the jaw for a bob, to the ears where the
/// rest hangs behind.
fn parted(w: &Wearer, scalp: &Scalp, out: &mut Piece) {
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
        },
    );
    if bob {
        curtain(detail(w), scalp, out);
    }
    let (parts, share) = match detail(w) {
        Detail::Close => (8, 1.),
        Detail::Near => (7, 1.),
        Detail::Middle => (5, 0.6),
        Detail::Far => return,
    };
    let mut seed = 500;
    // Under layers first: from half way up, then from the parting.
    for (row, many) in [(0, 9), (1, 11)] {
        let many = (many as f32 * share) as u32;
        for i in 0..many {
            for side in [1., -1.] {
                seed += 1;
                let own = |k: u32| hash(seed * 7 + k) - 0.5;
                let t = (i as f32 + 0.5 + 0.5 * own(1)) / many as f32;
                let from = if row == 0 {
                    spot(scalp, mix(62., 176., t) * side, mix(128., 116., t))
                } else {
                    // Along the parting to the crown and down the back of the head.
                    let z = mix(82., -92., t);
                    let x = PART.x * step(-70., 40., z) + side * mix(1.5, 14., step(-30., -80., z));
                    scalp
                        .on(Vec3::new(x, 200. - 60. * step(-40., -110., z), z))
                        .0
                };
                let end = if bob {
                    // Longer in front.
                    mix(-14., -4., t) + 9. * own(2)
                } else {
                    mix(66., 44., t)
                };
                let back = if bob { 0.12 } else { 0.75 };
                let way = |p: Vec3, _: f32| {
                    if p.y > 74. {
                        return aside(p, side, back);
                    }
                    // In a little at the ends.
                    let q = Vec3::new(p.x, 0., p.z + 10.).normalize_or(Vec3::ZERO);
                    Vec3::NEG_Y - q * 0.14 - Vec3::Z * 0.10 * back
                };
                let bunch = Bunch {
                    from,
                    end,
                    long: 400.,
                    half: if row == 0 { 15. } else { 17. } + 4. * own(4),
                    lift: if row == 0 {
                        [6., 13., 12.]
                    } else {
                        [6., if bob { 14. } else { 12. } + 3. * own(5), 13.]
                    },
                    way: &way,
                    falls: 74.,
                    blunt: if bob { 0.8 } else { 0.2 },
                };
                leaf(&bunch.stops(scalp, parts), 0.24, seed, fine, &swinging, out);
            }
        }
    }
}

/// The inner layer of hair that is cut at the jaw, so that one does not look through it.
fn curtain(detail: Detail, scalp: &Scalp, out: &mut Piece) {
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

/// Curls: a full head of round clumps, the strands wound in each.
fn curls(w: &Wearer, scalp: &Scalp, out: &mut Piece) {
    let fine = detail(w) == Detail::Close || w.detail.small() && !hats::worn(w);
    let hat = hats::worn(w);
    let full = if hat { 9. } else { 17. };
    *out = cap(
        w,
        scalp,
        &Cut {
            from: CROWN,
            // Far away it stands for the curls too.
            thick: &|_| full * if w.detail == Detail::Far { 1.1 } else { 0.78 },
            rise: 14.,
            furrow: 1.5,
            bunches: 19.,
        },
    );
    let (many, parts, size) = match detail(w) {
        Detail::Close => (205, 4, 1.12),
        Detail::Near => (195, 3, 1.15),
        Detail::Middle => (75, 3, 1.75),
        Detail::Far => return,
    };
    for i in 0..many {
        // Each turns half around itself, evenly over the head from the top down.
        let own = |k: u32| hash(i * 11 + k) - 0.5;
        let up = mix(1., -0.62, (i as f32 + 0.5) / many as f32);
        let turn = i as f32 * 2.399_963;
        let flat = (1. - up * up).sqrt();
        let (on, n) = scalp.on(MIDDLE + Vec3::new(turn.sin() * flat, up, turn.cos() * flat));
        let low = line(around(on), w.form.woman);
        if on.y < low + 5. {
            continue;
        }
        let deep = step(0., 26., on.y - low);
        let r = (12. + 7. * own(1)) * size * mix(0.65, 1., deep);
        let way = (n + Vec3::new(own(2), own(3), own(4)) * 0.45).normalize();
        let side = way.any_orthonormal_vector();
        let other = way.cross(side);
        let middle = on + n * (mix(0.5, full - 2.5, deep) + 3.5 * own(5));
        let hand = if own(6) > 0. { 1. } else { -1. };
        let stops: Vec<(Vec3, Vec3, f32)> = (0..=parts)
            .map(|k| {
                let t = k as f32 / parts as f32;
                let a = hand * (t * 3.0 + own(7) * 6.);
                let far = side * a.cos() + other * a.sin();
                let p = middle + (far * mix(0.85, 0.40, t) + way * (0.5 * t * (2. - t) - 0.2)) * r;
                let half = 0.80
                    * r
                    * step(-0.5, 0.3, t)
                    * (1. - ((t - 0.45) / 0.6).max(0.).powi(2)).max(0.1);
                (p, (way + far * 0.3).normalize(), half)
            })
            .collect();
        leaf(&stops, 0.55, i + 900, fine, &|_| HEAD, out);
    }
}

/// Locs down to the jaw and the neck, from a parting.
fn locs(w: &Wearer, scalp: &Scalp, out: &mut Piece) {
    *out = cap(
        w,
        scalp,
        &Cut {
            from: PART,
            thick: &|_| 5.,
            rise: 12.,
            furrow: 1.6,
            bunches: 17.,
        },
    );
    let (many, parts, cols, fat) = match detail(w) {
        Detail::Close => (10, 8, 4, 1.2),
        Detail::Near => (9, 5, 3, 1.5),
        Detail::Middle => (6, 4, 3, 1.8),
        Detail::Far => (4, 3, 3, 2.8),
    };
    let mut seed = 900;
    // The upper ones do not come out of a hat.
    for row in 0..if hats::worn(w) { 2 } else { 3 } {
        let many = many - u32::from(hats::worn(w));
        for i in 0..many {
            for side in [1., -1.] {
                seed += 1;
                let own = |k: u32| hash(seed * 7 + k) - 0.5;
                let t = (i as f32 + 0.5 + 0.3 * own(1)) / many as f32;
                let from = match row {
                    0 => spot(scalp, mix(66., 177., t) * side, 100.),
                    1 => spot(scalp, mix(54., 176., t) * side, 142.),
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
                let way = |p: Vec3, t: f32| {
                    let sway = Vec3::new(own(3), 0., own(4)) * 0.5 * (t * 7. + own(5) * 6.).sin();
                    if p.y > 72. {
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
                    lift: [2., [7., 12., 16.][row] + 3. * own(7), [6., 12., 17.][row]],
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
                    let mut c = Corner::new(p, n, Slot::Hair, swinging(q));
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

/// Hair to the jaw stays with the head but for its ends.
fn swinging(p: Vec3) -> Hold {
    HEAD.mix(hang(p), 0.45 * step(60., -20., p.y))
}

/// Long hair behind the shoulders: a sheet that leaves the back of the head, with locks on
/// it. It ends over a pack.
fn fall(w: &Wearer, out: &mut Piece) {
    let fine = detail(w) == Detail::Close;
    let scalp = Scalp::new(w.form);
    let end = if pack::worn(w) { -92. } else { -228. };
    // `u` from the right ear around the back to the left one, `v` from the head to the ends.
    let sheet = |u: f32, v: f32, lift: f32| {
        let y = mix(104., end + 26. * u * u, v);
        let a = 180. + 84. * u;
        let (on, n) = scalp.on(spot(&scalp, a, y.max(58.)));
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
        let free = Vec3::new(s * wide, y, back + (1. - c) * 62. - lift);
        let t = step(66., -20., y);
        let p = near.lerp(free, t);
        let out = n.lerp(Vec3::new(s * 0.8, 0.1, -c), t).normalize();
        (p, out)
    };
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
                let end = if inside { 0.84 + 0.07 * own(1) } else { 0.88 };
                let (p, n) = sheet(u, v * end, if inside { -9. + 2. * own(0) } else { wave });
                let across = Vec3::Y.cross(n) * 0.45 * own(2);
                let mut c = hair(p, if inside { (across - n).normalize() } else { n });
                c.hold = hang(p);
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
    let (many, parts) = match detail(w) {
        Detail::Close => (15, 8),
        Detail::Near => (11, 7),
        Detail::Middle => (7, 5),
        Detail::Far => return,
    };
    for i in 0..many {
        let own = |k: u32| hash(i * 13 + 300 + k) - 0.5;
        // From the sides to the middle, which lies on top.
        let side = if i % 2 == 0 { 1. } else { -1. };
        let u = side * mix(0.96, 0.04, (i as f32 + 0.5 * own(1)) / many as f32);
        let long = 1.0 + 0.10 * own(2);
        let stops: Vec<(Vec3, Vec3, f32)> = (0..=parts)
            .map(|k| {
                let t = k as f32 / parts as f32;
                let bend = 0.10 * own(3) * (t * 5. + own(4) * 6.).sin() * t;
                let (p, n) = sheet(u + bend, t * long, 4. + 4. * own(5));
                let half = (17. + 6. * own(6)) * step(-0.3, 0.3, t);
                (
                    p,
                    n,
                    half * (1. - ((t - 0.5) / 0.53).max(0.).powi(2)).max(0.03),
                )
            })
            .collect();
        leaf(&stops, 0.24, i + 300, fine, &hang, out);
    }
}

/// A ponytail: it leaves the head at the band, a little upward, and falls of its own weight
/// as a bunch of locks that end one after the other. Under a hat it is tied at the nape.
fn tail(w: &Wearer, out: &mut Piece) {
    let fine = detail(w) == Detail::Close;
    let tie = tied(w);
    let low = tie.y < 50.;
    let long = if pack::worn(w) { 0.72 } else { 1. };
    // Places on the middle of it from the band, mm.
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
    let parts = match w.detail {
        Detail::Close => 14,
        Detail::Near => 10,
        Detail::Middle => 6,
        Detail::Far => 4,
    };
    let spine = path(&spine, parts + 1);
    let fat = |t: f32| {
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
        ) * if low { 0.85 } else { 1. }
    };
    let hold = |p: Vec3| HEAD.mix(hang(p), step(tie.z + 2., tie.z - 20., p.z));
    let cols = match w.detail {
        Detail::Close => 10,
        Detail::Near => 8,
        Detail::Middle => 6,
        Detail::Far => 4,
    };
    let core: Vec<(Vec3, f32)> = (spine.iter().enumerate())
        .map(|(i, &p)| (head::at(p), fat(i as f32 / parts as f32) * 0.001))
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
        c.second = at.y - whole * 0.72;
        c.snow = 0.4;
        c
    });
    if !w.detail.small() {
        return;
    }
    // Locks around it, each a little apart from the others at its end.
    for k in 0..13u32 {
        let own = |i: u32| hash(k * 17 + 40 + i) - 0.5;
        let a = k as f32 * 2.399_963;
        let last = parts as f32 * (0.74 + 0.30 * (own(1) + 0.5));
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
                let far = fat(at / parts as f32).max(5. * t) * open;
                let half = 9.5 * step(-0.2, 0.3, t) * (1. - ((t - 0.4) / 0.63).max(0.).powi(2));
                (p + out * far, out, half.max(0.3) * (1. + 0.5 * own(4)))
            })
            .collect();
        leaf(&stops, 0.35, k + 40, fine, &hold, out);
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

/// Two plaits from behind the ears over the shoulders to the chest.
fn braids(w: &Wearer, out: &mut Piece) {
    let form = w.form;
    let scalp = Scalp::new(form);
    // Where a place on the head is on the 1.80 m skier, as the coat has it.
    let outside = |p: Vec3, room: f32| {
        let mut p = head::at(p);
        for _ in 0..4 {
            let q = form.sized_head(p);
            let q = Vec3::new(q.x, q.y - 0.14, q.z) / form.scale + Vec3::Y * 0.14;
            let (d, n, _) = slope(&|p| w.coat().away(p), q, 0.004);
            p += n * (room - d).max(0.);
        }
        (p - head::at(Vec3::ZERO)) * 1000.
    };
    let (rows, cols) = match detail(w) {
        Detail::Close => (34, 6),
        Detail::Near => (20, 3),
        Detail::Middle => (10, 4),
        Detail::Far => (5, 3),
    };
    for side in SIDES {
        let line = path(
            &[
                {
                    let (p, n) = scalp.on(spot(&scalp, 141., 42.));
                    p - n * 5.
                },
                Vec3::new(60., 4., -57.),
                Vec3::new(68., -26., -38.),
                Vec3::new(84., -64., 12.),
                Vec3::new(92., -112., 84.),
                Vec3::new(88., -180., 122.),
                Vec3::new(84., -250., 134.),
            ]
            .map(|p| {
                let p = p * Vec3::new(side, 1., 1.);
                if p.y < -40. { outside(p, 0.012) } else { p }
            }),
            rows + 1,
        );
        let hold = |p: Vec3| HEAD.mix(form.trunk_hold(head::at(p)), step(-6., -90., p.y));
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
