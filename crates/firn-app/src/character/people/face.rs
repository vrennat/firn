//! The bare head: skull, jaw, ears and neck as one cage with loops of points
//! round the eyes and the mouth, eyes in it, and the collar of a shirt round
//! the neck. What a helmet, goggles or a buff hides is left out.
//!
//! In millimetres from the head bone on a head of 235 mm: y up, z ahead, x to
//! the left of the skier. Eyes lie half way up the head, 64 mm apart; the face
//! is 140 mm wide at the cheekbones and 108 mm at the corners of the jaw.

use super::body::{Form, SIDES};
use super::cage::Cage;
use super::field::{bump, mix, step};
use super::hats::HEAD;
use super::material::{Material, Slot, Weave, shade};
use super::sew::{Corner, Piece};
use super::{Detail, Kind, Style, Wearer, cover, eyewear, hats};
use crate::character::look::{Look, Part, SKIN_TONES, linear};
use glam::{Vec2, Vec3};

const BUFF: u8 = 2;
const STUBBLE: u8 = 4;

pub const KIND: Kind = Kind {
    styles: &[
        Style {
            name: "Bare",
            like: 0,
        },
        Style {
            name: "Beard",
            like: STUBBLE,
        },
        Style {
            name: "Buff",
            like: BUFF,
        },
        Style {
            name: "Balaclava",
            like: BUFF,
        },
        Style {
            name: "Stubble",
            like: STUBBLE,
        },
    ],
    pieces: &[
        (&[Part::Headwear, Part::Eyewear, Part::Face], skin),
        (&[Part::Eyewear], eyes),
        (&[Part::Headwear], ears),
        (&[Part::Face, Part::Jacket, Part::Pack], shirt),
        (&[Part::Eyewear, Part::Face], cover::make),
    ],
    paint,
};

/// Whether chin and mouth are free, and the collar of the jacket folded down.
pub fn free(w: &Wearer) -> bool {
    w.style(Part::Face) != BUFF
}

fn paint(look: &Look, _: &Form) -> Vec<(Slot, Material)> {
    let tone = SKIN_TONES[usize::from(look.skin)];
    // Bright snow all around takes the palest to white otherwise.
    let skin = shade(
        linear([(tone >> 16) as u8, (tone >> 8) as u8, tone as u8]),
        0.86,
    );
    let cold = [skin[0] * 0.95, skin[1] * 0.52, skin[2] * 0.50];
    let hair = look.part(Part::Hair).dyes[0].linear();
    let beard = look.part(Part::Face).style == STUBBLE;
    // White of the eye, iris, pupil.
    let eye = [
        [0.44, 0.42, 0.385],
        [0.115, 0.10, 0.07],
        [0.006, 0.005, 0.005],
    ];
    vec![
        (
            Slot::Skin,
            Material::new([skin, cold, shade(hair, 0.6)], Weave::Skin)
                .gloss(0.16)
                .stubble(if beard { 0.5 } else { 0. }),
        ),
        (Slot::Eye, Material::new(eye, Weave::Smooth).gloss(0.85)),
        (
            Slot::Face,
            Material::of(look.part(Part::Face), Weave::Fleece).folds(0.0015),
        ),
    ]
}

/// From millimetres on the head to the 1.80 m skier.
pub fn at(p: Vec3) -> Vec3 {
    Vec3::new(0., 1.65, 0.) + p * 0.001
}

fn point(p: Vec3, slot: Slot) -> Corner {
    let mut c = Corner::new(at(p), Vec3::Y, slot, HEAD);
    c.snow = 0.1;
    c
}

/// Columns over half of the head, from the middle of the face to the back.
const HALF: usize = 12;
/// All around.
pub const COLS: usize = HALF * 2;
/// Row and columns of the faces that the eyes and the mouth replace.
const EYE: [usize; 2] = [9, 3];
const MOUTH: usize = 5;

/// Rows from the foot of the neck to above the hairline.
#[rustfmt::skip]
const ROWS: [[[f32; 3]; HALF + 1]; 16] = [
    // Neck.
    [[0., -118., 47.], [9., -118., 46.], [18., -117., 43.], [27., -116., 38.], [35., -115., 32.], [43., -114., 24.], [49., -112., 13.],
     [54., -110., 0.], [57., -108., -14.], [55., -106., -32.], [45., -105., -50.], [25., -105., -64.], [0., -105., -69.]],
    [[0., -76., 45.], [8., -76., 44.], [16., -75., 41.], [24., -74., 37.], [32., -74., 31.], [40., -74., 23.], [46., -74., 13.],
     [50., -74., 1.], [52., -74., -12.], [51., -74., -30.], [43., -74., -49.], [25., -75., -63.], [0., -76., -68.]],
    // Under the chin and along the jaw.
    [[0., -50., 58.], [8., -50., 57.], [16., -50., 54.], [23., -50., 49.], [30., -50., 43.], [37., -51., 34.], [43., -52., 23.],
     [48., -53., 10.], [51., -53., -5.], [51., -52., -25.], [45., -52., -47.], [26., -52., -62.], [0., -52., -67.]],
    // Edge of the chin and the jaw.
    [[0., -43., 86.], [9., -43., 85.], [17., -42., 81.], [24., -40., 74.], [31., -39., 65.], [38., -38., 54.], [45., -37., 40.],
     [50., -34., 24.], [53., -28., 6.], [53., -30., -20.], [47., -31., -47.], [27., -31., -63.], [0., -31., -67.]],
    // Front of the chin.
    [[0., -26., 97.], [9., -26., 96.], [17., -25., 91.], [24., -23., 84.], [33., -22., 76.], [42., -21., 65.], [50., -19., 49.],
     [56., -15., 30.], [58., -10., 9.], [55., -12., -17.], [48., -13., -46.], [27., -13., -64.], [0., -13., -69.]],
    // Under the lower lip: the foot of the mouth.
    [[0., -8., 93.5], [7., -8., 94.], [15., -7., 93.], [25., -4., 88.], [36., -5., 82.], [46., -5., 71.], [54., -3., 54.],
     [60., 0., 33.], [61., 4., 10.], [58., 2., -15.], [49., 2., -45.], [28., 2., -66.], [0., 2., -72.]],
    // The corners of the mouth.
    [[0., 9.5, 100.], [0., 9.5, 100.], [0., 9.5, 100.], [29., 9., 88.], [40., 11., 83.], [51., 13., 73.], [59., 15., 56.],
     [64., 17., 34.], [65., 18., 10.], [61., 16., -14.], [51., 16., -46.], [28., 16., -69.], [0., 16., -76.]],
    // Over the upper lip.
    [[0., 21.5, 101.5], [5., 21.5, 102.5], [13., 21., 100.], [23., 20., 93.], [38., 25., 86.], [52., 28., 76.], [62., 30., 58.],
     [67., 32., 35.], [69., 33., 10.], [64., 31., -14.], [53., 31., -50.], [29., 31., -74.], [0., 31., -81.]],
    // Foot of the nose and its wings.
    [[0., 30., 107.], [6.5, 29., 108.], [14.5, 29.5, 102.], [20., 30.5, 93.], [36., 38., 89.], [53., 41., 79.], [64., 43., 60.],
     [70., 45., 36.], [72., 46., 10.], [67., 45., -16.], [55., 45., -55.], [30., 45., -80.], [0., 45., -86.]],
    // The tip, the cheekbones, and under the eyes.
    [[0., 41., 121.], [7.5, 40., 117.], [15., 40., 103.], [19.5, 44., 92.], [33., 54., 88.5], [50., 56.5, 80.], [64., 57., 61.],
     [71., 58., 36.], [74., 59., 10.], [70., 59., -19.], [57., 60., -61.], [31., 60., -85.], [0., 60., -91.]],
    // Middle of the eyes.
    [[0., 59., 109.], [6.5, 58., 104.5], [12.5, 60., 94.], [17.0, 69., 84.6], [32., 70., 86.], [51.5, 71., 73.8], [63.5, 71., 59.],
     [71., 72., 35.], [75., 73., 9.], [72., 73., -23.], [59., 74., -66.], [32., 74., -89.], [0., 74., -95.]],
    // Between lid and brow.
    [[0., 77., 97.5], [7., 78., 96.5], [13., 82., 92.5], [20., 85., 87.8], [33., 87., 89.6], [48.5, 84., 80.5], [62.5, 84., 61.],
     [71.5, 86., 35.], [76.5, 88., 7.], [74., 89., -28.], [61., 90., -70.], [33., 90., -92.], [0., 90., -98.]],
    // Brows.
    [[0., 92., 103.], [8.5, 92., 103.5], [17., 93., 102.], [25., 95., 100.], [36., 97., 96.], [50., 95.5, 85.], [62., 97., 63.],
     [71.5, 100., 35.], [77., 104., 5.], [75., 106., -32.], [62., 107., -73.], [34., 107., -94.], [0., 107., -99.]],
    // Forehead.
    [[0., 118., 103.], [11., 118., 102.5], [22., 118., 100.], [33., 118., 95.], [44., 117., 86.], [54., 117., 73.], [63., 118., 54.],
     [70.5, 121., 31.], [75., 125., 2.], [73., 127., -35.], [60., 128., -73.], [33., 128., -92.], [0., 128., -97.]],
    [[0., 145., 94.], [11., 145., 93.], [22., 144., 90.], [32., 144., 84.], [42., 143., 75.], [51., 142., 62.], [59., 143., 45.],
     [65., 145., 23.], [68.5, 148., -3.], [66., 149., -35.], [54., 150., -65.], [30., 150., -81.], [0., 150., -86.]],
    [[0., 170., 70.], [10., 170., 69.], [19.5, 169.5, 66.5], [28., 169., 61.5], [36., 168., 54.], [43., 168., 43.5], [48., 168., 30.],
     [51.5, 169., 13.], [53., 170., -6.], [50.5, 170., -29.], [41., 170.5, -49.], [22.5, 171., -61.], [0., 171., -65.]],
];

/// Loops around an eye from its socket to the edges of the lids and into the head. They
/// begin at the inner corner and go under the eye to the outer one.
#[rustfmt::skip]
const LIDS: [[[f32; 3]; 8]; 4] = [
    [[19.4, 69.4, 82.6], [23.5, 63.4, 84.9], [32.5, 60.8, 86.4], [42.4, 63.2, 81.2], [48.6, 70.8, 74.8], [43.8, 78.6, 81.6], [33.0, 81.4, 87.4], [23.0, 77.8, 86.0]],
    [[20.2, 69.0, 81.6], [25.4, 66.4, 85.0], [32.4, 65.3, 86.5], [39.8, 66.8, 83.8], [46.2, 71.4, 75.8], [40.8, 75.0, 84.2], [32.6, 76.4, 87.3], [25.0, 73.9, 86.0]],
    [[20.8, 69.2, 80.0], [25.8, 66.9, 83.6], [32.4, 65.9, 85.0], [39.4, 67.3, 82.4], [45.4, 71.4, 74.6], [40.4, 74.4, 82.7], [32.6, 75.7, 85.7], [25.4, 73.4, 84.4]],
    [[21.4, 69.5, 74.0], [25.8, 65.0, 76.0], [32.4, 63.6, 77.0], [39.2, 65.0, 75.0], [44.8, 71.4, 69.0], [40.2, 77.0, 75.0], [32.6, 79.0, 77.0], [25.6, 76.0, 76.0]],
];
/// Middle of an eye, and its radius, mm.
const BALL: Vec3 = Vec3::new(32.3, 71., 74.8);
const ROUND: f32 = 12.1;

/// Loops around the mouth, half of each from the corner over the upper lip to its middle,
/// then from beside the corner along the lower lip: the border of the red, the fullest
/// line, where the lips meet, and behind the teeth.
#[rustfmt::skip]
const LIPS: [([[f32; 3]; 5], [[f32; 3]; 4]); 4] = [
    ([[26.0, 9.4, 89.4], [22.0, 12.2, 92.8], [15.0, 15.4, 98.6], [6.2, 18.2, 102.8], [0., 16.9, 102.9]],
     [[21.8, 6.0, 92.4], [15.0, 2.4, 96.6], [7.0, -0.2, 99.0], [0., -0.6, 99.4]]),
    ([[25.2, 9.5, 89.0], [21.0, 11.4, 93.4], [14.4, 13.0, 99.4], [6.0, 14.6, 104.6], [0., 13.8, 104.9]],
     [[20.8, 7.4, 93.0], [14.2, 5.2, 98.0], [6.8, 3.8, 101.8], [0., 3.6, 102.4]]),
    ([[24.6, 9.4, 88.2], [20.0, 9.9, 92.2], [13.6, 10.1, 97.6], [6.0, 10.6, 102.0], [0., 10.0, 102.2]],
     [[20.0, 9.0, 92.0], [13.6, 9.2, 97.4], [6.0, 9.5, 101.4], [0., 9.1, 101.6]]),
    ([[23.0, 9.3, 82.0], [19.0, 10.0, 84.0], [13.0, 10.4, 88.0], [6.0, 11.0, 91.0], [0., 10.6, 91.0]],
     [[19.0, 8.8, 84.0], [13.0, 8.6, 88.0], [6.0, 8.6, 91.0], [0., 8.4, 91.0]]),
];

/// How this face differs from the middle one: a point in millimetres on the left half.
fn own(form: &Form, p: Vec3) -> Vec3 {
    let (woman, girth) = (form.woman, form.girth);
    let mut q = p;
    let front = step(0., 60., p.z);
    // A narrower jaw and chin, smoother brows, a smaller nose, fuller lips.
    let jaw = step(45., -25., p.y) * step(-75., -40., p.y);
    q.x *= 1. - woman * 0.075 * jaw - woman * 0.02;
    q.x += (0.045 * girth * jaw + 0.02 * girth) * p.x;
    let brow = step(84., 95., p.y) * step(122., 104., p.y) * front;
    q.z -= 2.2 * woman * brow;
    let nose = step(17., 8., p.x) * step(22., 32., p.y) * step(74., 60., p.y) * front;
    q.z -= 3.4 * woman * nose;
    q.y += 1.6 * woman * nose;
    let lips = step(26., 12., p.x) * step(-4., 2., p.y) * step(21., 17., p.y) * front;
    q.y += woman * lips * (p.y - 9.6) * 0.14;
    q.z += woman * lips * 0.8;
    q
}

/// Colour of the skin: how cold it is goes into `loose`, and dark hairs into `trim`.
fn colour(c: &mut Corner, woman: f32) {
    // Before the face got its own shape.
    let p = Vec3::new(c.cloth.x, c.cloth.y, c.p.z) * 1000.;
    let x = p.x.abs();
    let near = |c: Vec2, r: Vec2| {
        let q = (Vec2::new(x, p.y) - c) / r;
        step(1., 0.1, q.length())
    };
    let front = step(20., 70., p.z);
    let cheek = near(Vec2::new(47., 42.), Vec2::new(27., 24.));
    let nose = near(Vec2::new(0., 38.), Vec2::new(20., 17.));
    let chin = near(Vec2::new(0., -26.), Vec2::new(22., 16.));
    let ear = if x > 73. { 0.7 } else { 0. };
    c.loose = (front * (0.85 * cheek + 0.75 * nose + 0.35 * chin)).max(ear);
    let nostril = (Vec2::new(x, p.z) - Vec2::new(7.5, 107.)) / Vec2::new(5., 7.);
    if (24.0..37.).contains(&p.y) {
        c.open *= mix(
            0.22,
            1.,
            step(0.4, 1.1, nostril.length()).max(step(31.5, 35., p.y)),
        );
    }
    // Brows: from over the inner corner of the eye up and out, thinner to the end.
    let t = ((x - 15.) / 37.).clamp(0., 1.);
    let middle = 91.8 + 6.4 * t - 6.8 * step(0.55, 1.15, t) * t + p.x.signum() * 0.5;
    let thick = mix(4.2, 1.7, t) * mix(1., 0.84, woman);
    let ends = (x - 13.5).min(53. - x) * 0.6;
    let brow = (thick - (p.y - middle).abs()).min(ends);
    if p.z > 50. && p.y > 84. {
        c.trim = brow * 0.001;
    }
}

/// Points of a loop around the mouth, from the left corner over the upper lip.
fn mouth((top, low): &([[f32; 3]; 5], [[f32; 3]; 4])) -> Vec<Vec3> {
    let mirror = |p: [f32; 3]| Vec3::new(-p[0], p[1], p[2]);
    let mut out: Vec<Vec3> = top.iter().map(|&p| p.into()).collect();
    out.extend(top[..4].iter().rev().map(|&p| mirror(p)));
    out.extend(low[..3].iter().map(|&p| mirror(p)));
    out.extend(low.iter().rev().map(|&p| Vec3::from(p)));
    out
}

fn skin(w: &Wearer) -> Piece {
    let (hat, goggles) = (hats::worn(w), eyewear::over_eyes(w));
    if hat && goggles && !free(w) {
        return Piece::default();
    }
    let form = w.form;
    let mut cage = Cage::default();
    // `lip` is a distance into the red, `lash` into dark hair, mm.
    let add = |cage: &mut Cage, p: Vec3, lip: f32, open: f32, lash: f32| -> u32 {
        let half = Vec3::new(p.x.abs(), p.y, p.z);
        let mut q = own(form, half);
        q.x *= if p.x < 0. { -1. } else { 1. };
        // Nobody is the same on both sides.
        q += Vec3::new(
            0.7 * step(30., 0., half.x) * step(20., 40., p.y),
            0.5 * p.x.signum(),
            0.,
        ) * step(40., 80., p.z);
        let mut c = point(q, Slot::Skin);
        c.cloth = Vec2::new(p.x, p.y) * 0.001;
        (c.second, c.trim, c.open) = (lip * 0.001, lash * 0.001, open);
        cage.push(c)
    };
    let mut rows: Vec<Vec<u32>> = vec![];
    for (r, row) in ROWS.iter().enumerate() {
        rows.push(
            (0..COLS)
                .map(|k| {
                    let (c, side) = if k <= HALF { (k, 1.) } else { (COLS - k, -1.) };
                    if (r == MOUTH + 1 && c < 3) || (r == EYE[0] + 1 && c == 4) {
                        return u32::MAX;
                    }
                    let [x, y, z] = row[c];
                    let shade = match r {
                        0 | 1 => 0.7,
                        2 => mix(0.6, 1., step(20., -10., z)),
                        // Under the tip of the nose, and the sockets.
                        8 if c < 3 => 0.72,
                        10 | 11 if c == 3 => 0.75,
                        11 if c == 4 => 0.80,
                        5 if c < 3 => 0.86,
                        _ => 1.,
                    };
                    let lip = if (MOUTH..MOUTH + 3).contains(&r) && c < 4 {
                        -4.
                    } else {
                        -20.
                    };
                    add(&mut cage, Vec3::new(x * side, y, z), lip, shade, -12.)
                })
                .collect(),
        );
    }
    for r in 0..ROWS.len() - 1 {
        for k in 0..COLS {
            let j = (k + 1) % COLS;
            let ids = [rows[r][k], rows[r][j], rows[r + 1][j], rows[r + 1][k]];
            if ids.iter().all(|&i| i != u32::MAX) {
                cage.faces.push(ids);
            }
        }
    }
    let loops = |cage: &mut Cage, rings: Vec<Vec<u32>>, turned: bool| {
        for pair in rings.windows(2) {
            // From the outer ring to the inner one, clockwise or the other way.
            if turned {
                cage.band(&pair[1], &pair[0]);
            } else {
                cage.band(&pair[0], &pair[1]);
            }
        }
    };
    for side in SIDES {
        let col = |c: usize| if side > 0. { c } else { (COLS - c) % COLS };
        let [r, c] = EYE;
        let around = [
            (r + 1, c),
            (r, c),
            (r, c + 1),
            (r, c + 2),
            (r + 1, c + 2),
            (r + 2, c + 2),
            (r + 2, c + 1),
            (r + 2, c),
        ];
        let mut rings = vec![around.map(|(r, c)| rows[r][col(c)]).to_vec()];
        for (n, ring) in LIDS.iter().enumerate() {
            let ids = ring.iter().enumerate().map(|(i, &[x, y, z])| {
                // The upper lid throws a shadow, the lashes are on its edge.
                let shade = [0.80, 0.70, 0.45, 0.2][n] * if i > 4 { 0.85 } else { 1. };
                let upper = i > 4;
                let lash = [
                    -5.,
                    if upper { 0.7 } else { -0.7 },
                    if upper { 1. } else { -0.2 },
                    1.,
                ][n];
                add(&mut cage, Vec3::new(x * side, y, z), -20., shade, lash)
            });
            rings.push(ids.collect());
        }
        cage.crease(&rings[2]);
        cage.crease(&rings[3]);
        loops(&mut cage, rings, side < 0.);
    }
    let mut ring: Vec<u32> = vec![rows[MOUTH + 1][3]];
    ring.extend([3, 2, 1, 0, COLS - 1, COLS - 2, COLS - 3].map(|k| rows[MOUTH + 2][k]));
    ring.push(rows[MOUTH + 1][COLS - 3]);
    ring.extend([COLS - 3, COLS - 2, COLS - 1, 0, 1, 2, 3].map(|k| rows[MOUTH][k]));
    let mut rings = vec![ring];
    for (n, own) in LIPS.iter().enumerate() {
        let lip = [0., 3., 3.4, 3.][n];
        let shade = [0.95, 1., 0.45, 0.1][n];
        let ids = mouth(own).into_iter();
        rings.push(ids.map(|p| add(&mut cage, p, lip, shade, -5.)).collect());
    }
    cage.crease(&rings[3]);
    cage.close(&rings[4]);
    loops(&mut cage, rings, false);
    let top = &rows[ROWS.len() - 1];
    let ring: Vec<u32> = (0..COLS).map(|k| top[(k + COLS - 3) % COLS]).collect();
    cage.dome(&ring, |u, v| {
        let (x, z) = ((u - 0.5) * 2., (0.5 - v) * 2.);
        let far = (x * x + z * z).sqrt() * 0.62;
        let p = Vec3::new(x * 34., 170. + 20. * (1. - far * far * 1.3), z * 40. + 2.);
        let mut c = point(p, Slot::Skin);
        c.cloth = Vec2::new(p.x, p.y) * 0.001;
        c
    });
    cage.fit();
    let (rounds, target) = match w.detail {
        Detail::Close => (2, 4200),
        Detail::Near => (2, 2600),
        Detail::Middle => (1, 1300),
        Detail::Far => (1, 260),
    };
    for _ in 0..rounds {
        cage = cage.smoothed();
    }
    let mut out = cage.piece();
    for c in &mut out.corners {
        colour(c, form.woman);
        let p = (c.p - at(Vec3::ZERO)) * 1000.;
        // The neck goes with the collars round it.
        c.hold = HEAD.mix(form.trunk_hold(c.p), step(-42., -76., p.y));
    }
    let whole = out.tris.len();
    // Every hair covers the back and the top of the head.
    let bald = |p: Vec3| {
        let q = (p - at(Vec3::ZERO)) * 1000.;
        q.y > 172. || (q.y > 40. && q.z < -48.)
    };
    let corners = &out.corners;
    (out.tris).retain(|t| !t.iter().all(|&i| bald(corners[i as usize].p)));
    if hat {
        out.under(&hats::lining, &|p| hats::brim(p) - p.y);
    }
    if !free(w) {
        out.under(&cover::away, &|p| cover::past(goggles, p));
    }
    // Eyes and mouth keep what the back of the head can spare.
    // What is left stays as fine.
    out.thin(target * out.tris.len() / whole, |p| {
        let q = (p - at(Vec3::ZERO)) * 1000.;
        let x = q.x.abs();
        let eye = bump((Vec2::new(x, q.y) - Vec2::new(33., 74.)).length() / 34.);
        let mouth = bump((Vec2::new(x * 0.7, q.y) - Vec2::new(0., 9.)).length() / 24.);
        0.6 + step(55., 85., q.z) * (2. + 9. * eye.max(mouth))
    });
    out.sized_head(form)
}

/// The balls of the eyes, as far as the lids leave them open.
fn eyes(w: &Wearer) -> Piece {
    let mut out = Piece::default();
    if eyewear::over_eyes(w) {
        return out;
    }
    for side in SIDES {
        let mut cage = Cage::default();
        let mut last: Vec<u32> = vec![];
        // Rings by their angle from the middle of the pupil: iris and pupil end
        // on two.
        for a in [1.35f32, 0.85, 0.54, 0.43, 0.20, 0.10] {
            let ring = (0..12).map(|k| {
                let (s, c) = (std::f32::consts::TAU * k as f32 / 12.).sin_cos();
                let out = Vec3::new(c * a.sin(), s * a.sin(), a.cos());
                // They look at a point a few metres ahead on the snow.
                let out = glam::Quat::from_euler(glam::EulerRot::XYZ, 0.06, -0.02 * side, 0.) * out;
                let p = BALL * Vec3::new(side, 1., 1.) + out * ROUND;
                let mut c = point(p, Slot::Eye);
                c.second = (0.54 - a) * ROUND * 0.001;
                c.trim = (0.20 - a) * ROUND * 0.001;
                c.open = step(76.0, 70.0, p.y) * 0.45 + 0.25;
                c.snow = 0.;
                cage.push(c)
            });
            let ring: Vec<u32> = ring.collect();
            if !last.is_empty() {
                cage.band(&last, &ring);
            }
            last = ring;
        }
        cage.close(&last);
        out.add(cage.piece());
    }
    out.sized_head(w.form)
}

/// Outline of an ear around its middle, from the front up and back: ahead, up, mm.
#[rustfmt::skip]
const EAR: [[f32; 2]; 12] = [
    [12., 4.], [13., 14.], [10., 24.], [2., 30.], [-8., 29.], [-16., 21.], [-18., 8.], [-15., -5.], [-10., -17.], [-2., -28.],
    [6., -30.], [10., -14.],
];
/// How large each ring of an ear is, how far out, and how much light it gets.
const RIM: [(f32, f32, f32); 7] = [
    (0.70, -5., 0.6),
    (0.90, 5., 0.7),
    (1.0, 11., 1.),
    (0.93, 13.5, 1.),
    (0.79, 9.5, 0.7),
    (0.62, 10.5, 0.9),
    (0.40, 2., 0.4),
];

fn ears(w: &Wearer) -> Piece {
    let mut out = Piece::default();
    if hats::worn(w) || w.detail == Detail::Far {
        return out;
    }
    for side in SIDES {
        let mut cage = Cage::default();
        let mut last: Vec<u32> = vec![];
        for (n, (size, out, open)) in RIM.into_iter().enumerate() {
            let ring = EAR.iter().map(|&[ahead, up]| {
                // The front of the ear lies on the cheek, the back stands off.
                let back = step(14., -14., ahead);
                let lobe = step(-12., -26., up);
                let out = mix(out * 0.30, out * 1.15, back) * mix(1., 0.75, lobe);
                let size = size * if n > 3 { mix(1., 0.75, lobe) } else { 1. };
                let mut c = point(
                    Vec3::new(
                        (74.5 + out) * side,
                        66. + up * size + if n > 4 { 1.5 } else { 0. },
                        -9. + ahead * size - up * 0.14,
                    ),
                    Slot::Skin,
                );
                // Out of the way of the beard, and cold.
                c.cloth = Vec2::new(0., 0.2);
                (c.open, c.loose) = (open, 0.75);
                cage.push(c)
            });
            let mut ring: Vec<u32> = ring.collect();
            if side > 0. {
                ring.reverse();
            }
            if !last.is_empty() {
                cage.band(&last, &ring);
            }
            last = ring;
        }
        let ends: Vec<Corner> = last.iter().map(|&i| cage.points[i as usize]).collect();
        let middle = ends.iter().map(|c| c.p).sum::<Vec3>() / 12.;
        cage.dome(&last, |u, v| {
            let near = |i: usize| ends[i % 12].p;
            let i = (u * 3.) as usize;
            let p = near(i) + near(9 - i) + middle * 2. + near(3 + (v * 3.) as usize);
            let mut c = ends[0];
            (c.p, c.open, c.loose) = (p / 5., 0.35, 0.6);
            c
        });
        let mut ear = cage.smoothed().piece();
        ear.thin(if w.detail == Detail::Middle { 130 } else { 340 }, |_| 1.);
        out.add(ear);
    }
    out.sized_head(w.form)
}

/// The collar of the layer under the jacket. It closes the gap between a bare
/// neck and the jacket, so that nobody looks down inside.
fn shirt(w: &Wearer) -> Piece {
    let mut out = Piece::default();
    let cols = match w.detail {
        Detail::Close => 28,
        Detail::Near => 20,
        _ => 12,
    };
    // Height and room round the neck, m, the light, and how far it faces outward: the
    // fold inside faces the neck.
    const ROWS: [(f32, f32, f32, f32); 8] = [
        (1.535, -0.0200, 0.15, -1.),
        (1.5600, -0.0030, 0.3, -1.),
        (1.5740, 0.0015, 0.7, -0.4),
        (1.5755, 0.0040, 0.9, 0.2),
        (1.5725, 0.0062, 0.8, 1.),
        (1.556, 0.0080, 0.6, 1.),
        (1.532, 0.0320, 0.4, 1.),
        (1.500, 0.0900, 0.15, 1.),
    ];
    let form = w.form;
    // A buff covers all but the foot of it.
    let rows = if free(w) { &ROWS[..] } else { &ROWS[4..] };
    for &(y, room, open, way) in rows {
        for k in 0..=cols {
            let (s, c) = (k as f32 / cols as f32 * std::f32::consts::TAU).sin_cos();
            // It dips in front.
            let up = y - 0.010 * c.max(0.) * step(1.53, 1.56, y);
            let at = |room: f32| Vec3::new(s * (0.0525 + room), up, -0.0115 + c * (0.0575 + room));
            // The foot of it reaches out to the jacket and stays under it.
            let mut room = room;
            while room > 0.009 && w.coat().away(at(room)) > -0.010 {
                room -= 0.003;
            }
            let p = at(room);
            let n = Vec3::new(s * way, 0.6, c * way).normalize();
            let mut corner = Corner::new(p, n, Slot::Lining, HEAD);
            corner.hold = form.trunk_hold(p);
            corner.cloth = Vec2::new(k as f32 / cols as f32 * 0.35, y);
            (corner.open, corner.snow) = (open, 0.1);
            // As wide as the neck above and as the jacket below.
            corner.p = form.sized(p).lerp(form.sized_head(p), step(1.52, 1.56, y));
            out.corners.push(corner);
        }
    }
    let across = cols as u32 + 1;
    for r in 0..rows.len() as u32 - 1 {
        for k in 0..across - 1 {
            let (a, b) = (r * across + k, (r + 1) * across + k);
            out.tris.extend([[a, b, b + 1], [a, b + 1, a + 1]]);
        }
    }
    out
}

/// Where the skin is, mm, in column `k` of [`COLS`] at height `y`.
pub fn place(form: &Form, k: usize, y: f32) -> Vec3 {
    let (c, side) = if k > HALF { (COLS - k, -1.) } else { (k, 1.) };
    let last = ROWS.len() - 1;
    // The row after the last one lies on the dome.
    let row = |r: usize| match r {
        _ if r <= last => Vec3::from(ROWS[r][c]),
        _ => Vec3::from(ROWS[last][c]) * Vec3::new(0.64, 1., 0.64) + Vec3::Y * 14.,
    };
    let r = (1..last).find(|&r| row(r).y > y).unwrap_or(last);
    let (a, b) = (row(r - 1), row(r));
    let t = ((y - a.y) / (b.y - a.y)).clamp(0., 1.);
    // A round line through the rows, as the smoothed head has it.
    let way = |a: Vec3, b: Vec3| (b - a) / (b.y - a.y);
    let high = b.y - a.y;
    let (from, to) = (way(row(r.max(2) - 2), b) * high, way(a, row(r + 1)) * high);
    let p = a.lerp(b, t) + ((from - b + a) * (1. - t) + (b - a - to) * t) * (t * (1. - t));
    own(form, p) * Vec3::new(side, 1., 1.)
}
