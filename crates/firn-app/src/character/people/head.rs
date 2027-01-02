//! The bare head: skull, jaw and neck as one cage with loops of points round the eyes
//! and the mouth, eyes with lashes in it, and ears. What a helmet, goggles or a buff
//! hides is left out.
//!
//! In millimetres from the head bone on a head of 235 mm: y up, z ahead, x to
//! the left of the skier. Eyes lie half way up the head, 64 mm apart; the face
//! is 140 mm wide at the cheekbones and 108 mm at the corners of the jaw.
//!
//! All numbers here are the middle face. What makes it somebody's own stands in
//! [`Traits`](super::traits::Traits).

use super::body::{Form, SIDES};
use super::cage::Cage;
use super::field::{bump, mix, noise, step};
use super::hats::HEAD;
use super::material::Slot;
use super::sew::{Corner, Piece};
use super::traits::Traits;
use super::{Detail, Wearer, cover, eyewear, face, hair, hats};
use crate::character::look::Part;
use glam::{Vec2, Vec3};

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
const EYE: [usize; 2] = [10, 3];
const MOUTH: usize = 5;

/// Rows from the foot of the neck to above the hairline. The third and the fourth climb
/// from the chin to the corner of the jaw.
#[rustfmt::skip]
const ROWS: [[[f32; 3]; HALF + 1]; 17] = [
    // Neck.
    [[0., -118., 42.], [8.5, -118., 41.], [17., -117., 38.], [25., -116., 33.], [33., -115., 27.], [40., -114., 20.], [46., -112., 10.],
     [51., -110., -1.], [54., -108., -14.], [52., -106., -32.], [43., -105., -50.], [24., -105., -64.], [0., -105., -69.]],
    [[0., -78., 40.], [7.5, -78., 39.], [15., -77., 36.], [22.5, -76., 31.5], [30., -74., 25.5], [37., -72., 18.], [42.5, -69., 9.],
     [46.5, -66., -1.], [48.5, -64., -13.], [47.5, -66., -30.], [41., -70., -48.], [24., -73., -62.], [0., -74., -67.]],
    // Under the chin and along the jaw.
    [[0., -51., 56.], [8., -51., 55.5], [16., -50., 52.5], [22.5, -48., 47.], [28.5, -44.5, 40.], [34., -39.5, 31.], [39., -33., 20.],
     [43.5, -25., 7.5], [47., -16., -6.], [48.5, -18., -25.], [44., -30., -47.], [26., -38., -62.], [0., -40., -67.]],
    // Edge of the chin and the jaw.
    [[0., -43., 87.], [9., -43., 86.], [17., -42., 81.], [24., -39.5, 72.5], [31.5, -35.5, 62.], [39.5, -29.5, 49.5], [46.5, -21.5, 34.5],
     [51.5, -12., 18.], [53.5, -2., 3.], [53., 4., -17.], [47.5, -8., -47.], [27., -13., -65.], [0., -14., -70.]],
    // Front of the chin.
    [[0., -27., 98.5], [9., -27., 97.5], [17., -25.5, 92.], [24.5, -23., 83.], [33.5, -19., 73.5], [43., -13.5, 61.], [50., -6., 44.],
     [55., 3., 25.], [57.5, 12., 8.], [56., 18., -14.], [49., 8., -47.], [28., 3., -67.], [0., 2., -73.]],
    // Under the lower lip: the foot of the mouth.
    [[0., -8.5, 95.], [7., -8.5, 95.], [15., -7.5, 93.], [25., -5., 88.], [36., -2., 81.], [46.5, 3., 69.], [54.5, 9., 50.5],
     [59.5, 16., 29.5], [62., 23., 9.], [60., 28., -13.], [51., 21., -49.], [29., 17., -70.], [0., 16., -77.]],
    // The corners of the mouth.
    [[0., 9.5, 100.], [0., 9.5, 100.], [0., 9.5, 100.], [28., 10.8, 89.], [39.5, 13., 84.], [51., 18., 73.], [59.5, 22.5, 54.],
     [64.5, 27., 32.], [67., 32., 10.], [64., 36., -13.], [53., 33., -53.], [30., 31., -76.], [0., 30., -82.]],
    // Over the upper lip.
    [[0., 21.5, 102.5], [5., 21.5, 103.], [13., 21., 100.5], [22.5, 20.5, 94.], [37., 26., 88.], [52., 32., 76.5], [62.5, 35.5, 57.5],
     [68., 39., 33.5], [70.5, 43., 10.], [67., 46., -14.], [55., 45., -57.], [31., 44., -81.], [0., 43., -87.]],
    // Foot of the nose and its wings.
    [[0., 31., 104.5], [6., 31., 104.], [13.6, 31.5, 99.5], [21.2, 33.6, 92.2], [35.5, 39., 90.5], [52.5, 43., 80.], [64.5, 46., 60.5],
     [70.5, 49., 35.], [73., 52., 10.], [69., 54., -16.], [56.5, 54., -61.], [32., 54., -86.], [0., 53., -92.]],
    // The rim of the nostrils.
    [[0., 35.5, 118.0], [6.6, 36., 114.8], [15.2, 35.6, 103.6], [22.4, 39.6, 92.0], [34.5, 45.5, 90.], [51.5, 49.5, 80.3], [64.7, 51.5, 60.4],
     [71., 54., 35.], [73.7, 57., 9.6], [70.2, 58.5, -17.4], [57.4, 59., -62.8], [32.4, 59., -87.8], [0., 58., -93.8]],
    // The tip, the cheekbones, and under the eyes.
    [[0., 45., 123.], [6.6, 45.4, 118.4], [15.4, 42.4, 102.6], [21.6, 48., 92.8], [33., 54., 88.5], [50., 57., 80.], [65., 58., 60.],
     [71.5, 60., 35.], [74.5, 63., 9.], [71.5, 64., -19.], [58.5, 65., -65.], [33., 65., -90.], [0., 64., -96.]],
    // Middle of the eyes.
    [[0., 60., 110.], [4.6, 60., 107.5], [9., 62., 99.], [13.2, 69.5, 88.5], [32., 70., 86.], [55., 72., 71.5], [64.5, 72., 58.],
     [71.5, 73., 34.], [75.5, 75., 7.], [73., 76., -23.], [60., 77., -69.], [33., 77., -93.], [0., 77., -99.]],
    // Between lid and brow.
    [[0., 78., 98.5], [6.5, 79., 97.5], [12., 82.5, 93.5], [19., 85.5, 88.5], [33., 87., 90.], [50., 84.5, 81.5], [63., 85., 60.],
     [71.5, 88., 33.], [76.5, 90., 4.], [74.5, 91., -28.], [61.5, 92., -72.], [34., 92., -95.], [0., 92., -101.]],
    // Brows.
    [[0., 93., 103.5], [8.5, 93., 104.], [17., 94., 102.5], [25.5, 95.5, 100.], [37., 97., 95.5], [51., 96.5, 84.5], [62.5, 98., 61.],
     [71., 102., 32.], [77., 106., 1.], [75.5, 108., -32.], [62., 109., -74.], [34., 109., -96.], [0., 109., -101.]],
    // Forehead.
    [[0., 119., 103.], [11., 119., 102.5], [22., 119., 100.], [33., 119., 94.5], [44., 118., 85.5], [54., 118., 72.5], [63., 119., 53.],
     [70., 122., 28.], [75.5, 126., -1.], [73.5, 128., -35.], [60.5, 129., -73.], [33., 129., -92.], [0., 129., -98.]],
    [[0., 146., 93.], [11., 146., 92.], [22., 145., 89.], [32., 145., 83.], [42., 144., 74.], [51., 143., 61.], [59., 144., 44.],
     [65., 146., 22.], [69., 149., -4.], [67., 150., -35.], [55., 151., -66.], [30., 151., -83.], [0., 151., -88.]],
    [[0., 170., 70.], [10., 170., 69.], [19.5, 169.5, 66.5], [28., 169., 61.5], [36., 168., 54.], [43., 168., 43.5], [48.5, 168., 30.],
     [52., 169., 13.], [54., 170., -6.], [51.5, 170., -29.], [42., 170.5, -50.], [23., 171., -63.], [0., 171., -67.]],
];

/// Middle of an eye, and half of it in each direction, mm. Wider than a ball, so that
/// it fills the corners.
const BALL: Vec3 = Vec3::new(32., 71., 73.5);
const ROUND: Vec3 = Vec3::new(17., 15., 13.5);
/// The edge of the lids around the middle of the eye, and the line around them where the lid
/// folds and the socket begins, that one with its depth on the head. Both begin at the inner
/// corner and go under the eye to the outer one.
#[rustfmt::skip]
const LIDS: [[f32; 2]; 8] = [[-13.9, -1.1], [-7.9, -3.5], [0.3, -4.4], [8.5, -3.1], [14.6, 0.6], [8.4, 3.8], [0., 4.7], [-7.9, 3.4]];
#[rustfmt::skip]
const FOLD: [[f32; 3]; 8] = [
    [16.4, 68.2, 82.6], [22.6, 62.4, 85.4], [32.4, 60.2, 86.6], [42.8, 62.2, 82.4], [50.6, 71.6, 74.8], [43.4, 79.0, 83.0], [32.2, 80.6, 87.4], [22.0, 77.8, 87.0],
];

/// A place on the eye, `lift` mm before it.
fn on_eye([x, y]: [f32; 2], lift: f32) -> Vec3 {
    let r = ROUND + lift;
    let deep = (1. - (x / r.x).powi(2) - (y / r.y).powi(2))
        .max(0.04)
        .sqrt();
    BALL + Vec3::new(x, y, deep * r.z)
}

/// Loops around the mouth, half of each from the corner over the upper lip to its middle,
/// then from beside the corner along the lower lip: the border of the red, the fullest
/// line, where the lips meet, and behind the teeth.
#[rustfmt::skip]
const LIPS: [([[f32; 3]; 5], [[f32; 3]; 4]); 4] = [
    ([[24.9, 10.1, 89.4], [20.9, 12.0, 92.8], [14.2, 14.3, 98.6], [5.9, 16.7, 102.8], [0., 15.3, 102.9]],
     [[20.7, 5.6, 92.4], [14.2, 1.3, 96.6], [6.6, -1.7, 99.0], [0., -2.2, 99.4]]),
    ([[24.1, 10.2, 89.0], [19.9, 11.1, 93.4], [13.7, 11.9, 99.4], [5.7, 13.1, 104.6], [0., 12.2, 104.9]],
     [[19.8, 6.8, 93.0], [13.5, 4.1, 98.0], [6.5, 2.3, 101.8], [0., 2.0, 102.4]]),
    ([[23.6, 10.3, 88.4], [19.0, 9.0, 92.4], [12.9, 8.3, 97.8], [5.7, 8.4, 102.2], [0., 7.8, 102.4]],
     [[19.0, 8.8, 92.2], [12.9, 8.0, 97.6], [5.7, 8.0, 101.8], [0., 7.5, 102.0]]),
    ([[21.8, 9.0, 82.0], [18.1, 9.3, 84.0], [12.3, 9.1, 88.0], [5.7, 9.5, 91.0], [0., 9.0, 91.0]],
     [[18.1, 8.1, 84.0], [12.3, 7.3, 88.0], [5.7, 7.1, 91.0], [0., 6.8, 91.0]]),
];

/// Shade the planes of the face even in the flat light from the snow. The flush
/// follows the cheekbone up towards the temple.
fn colour(c: &mut Corner) {
    // Before the face got its own shape.
    let p = Vec3::new(c.cloth.x, c.cloth.y, c.seam) * 1000.;
    if p.z <= 20. || !(-42. ..=81.).contains(&p.y) {
        return;
    }
    let x = p.x.abs();
    let near = |left: f32, up: f32, wide: f32, high: f32| {
        let q = Vec2::new((x - left) / wide, (p.y - up) / high);
        step(1., 0.1, q.length())
    };
    let front = step(20., 70., p.z);
    let cheek = near(44., 43. + 0.28 * (x - 44.), 32., 22.);
    let nose = near(0., 40., 20., 20.);
    let chin = near(0., -26., 22., 16.);
    c.loose = front * (0.76 * cheek + 0.68 * nose + 0.30 * chin);

    // The sides of the bridge narrow towards the brow. Leave the ridge
    // and the tops of the cheeks in the light.
    let bridge = near(12. - 0.13 * (p.y - 48.), 57., 9., 24.);
    let hollow = near(48., 18. + 0.55 * (x - 48.), 25., 24.);
    let philtrum = near(0., 23., 6., 9.);
    let under_lip = near(0., -6., 19., 8.);
    c.open *= 1. - front * (0.14 * bridge + 0.10 * hollow + 0.12 * philtrum + 0.18 * under_lip);
}

/// Break up the rows of freckle cells in the skin shader. Work in millimetres
/// on the unsculpted face, independent of vertex order, gear and subdivision.
/// The same map stays in place as the freckle control brings out fainter spots.
pub(super) fn skin_uv(uv: Vec2, depth: f32) -> Vec2 {
    let [x, y] = (uv * 1000.).to_array();
    // Keep the nostrils, smile lines, lower lids and the back of the head fixed.
    let cheek = step(16., 34., x.abs()) * step(23., 35., y);
    let band = cheek.max(step(39., 47., y)) * step(60., 52., y) * step(0.04, 0.065, depth);
    if band == 0. {
        return uv;
    }
    // Two independent offsets on a slant across the grain. Signed x gives
    // each cheek its own clusters without a discontinuity at the nose.
    let q = Vec2::new(0.08 * x + 0.05 * y, 0.08 * y - 0.05 * x);
    let jitter = Vec2::new(noise(q), noise(Vec2::new(q.y + 17., q.x - 7.)));
    uv + (jitter - 0.5) * (0.005 * band)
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

pub fn skin(w: &Wearer) -> Piece {
    let hat = w.style(Part::Headwear);
    // A hood leaves the forehead free, but not over a balaclava.
    let closed = hats::closed(w) && (hat != hats::HOOD || cover::whole(w));
    if closed && eyewear::sealed(w) && !face::free(w) {
        return Piece::default();
    }
    let bearded = w.style(Part::Face) == face::BEARD;
    let mut form = w.form.clone();
    if bearded {
        // The hairs stand straight out of the skin and would part over a sharper edge.
        // They hide it anyway.
        form.face.edge = form.face.edge.min(2.4);
    }
    let form = &form;
    let mut cage = Cage::default();
    let face_point = form.face_point();
    // `lip` is a distance into the red, `lash` into dark hair, mm.
    let add = |cage: &mut Cage, p: Vec3, lip: f32, open: f32, lash: f32| -> u32 {
        let half = Vec3::new(p.x.abs(), p.y, p.z);
        let mut q = face_point(half);
        q.x *= if p.x < 0. { -1. } else { 1. };
        let mut c = point(q, Slot::Skin);
        // All three on the middle face, for what is drawn on it.
        c.cloth = Vec2::new(p.x, p.y) * 0.001;
        c.seam = p.z * 0.001;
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
                        // Under the tip of the nose, behind its wings, and the sockets.
                        8 if c < 3 => 0.70,
                        8 | 9 if c == 3 => 0.76,
                        9 if c < 3 => 0.90,
                        11 | 12 if c == 3 => 0.90,
                        12 if c == 4 => 0.86,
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
        // The fold of the lids, their edge outside and inside, and behind the eye.
        for n in 0..4 {
            let ids = (0..8).map(|i| {
                let upper = i > 4;
                let [x, y] = form.face.lid(LIDS[i]);
                let folded = form.face.eyes[3];
                let p = match n {
                    0 if upper => Vec3::from(FOLD[i]) + Vec3::new(0., -2.4, 0.6) * folded,
                    0 => Vec3::from(FOLD[i]),
                    1 => on_eye([x, y], if upper { 2.4 } else { 1.6 }),
                    2 => on_eye([x * 0.985, y * 0.94], 0.5),
                    _ => on_eye([x * 1.02, y * 1.10], -2.5),
                };
                // The upper lid throws a shadow, the lashes are on its edge.
                let shade = [0.86, 0.85, 0.5, 0.2][n] * if n == 0 && upper { 0.85 } else { 1. };
                // Without a fold that comes down one sees a line over the lid.
                let lash = [
                    mix(-5., -2.2, folded),
                    if upper { 0.7 } else { -0.9 },
                    if upper { 1. } else { -0.2 },
                    1.,
                ][n];
                add(&mut cage, p * Vec3::new(side, 1., 1.), -20., shade, lash)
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
        // The upper lip turns away from the sky. The lower one catches it.
        let ids = mouth(own).into_iter().map(|p| {
            let shade = [0.95, mix(1., 0.82, step(8., 12., p.y)), 0.43, 0.25][n];
            add(&mut cage, p, lip, shade, -5.)
        });
        rings.push(ids.collect());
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
    // Up close, keep the even grid of the first subdivision. Thinning a
    // second pass back to size leaves long facets over the cheeks and jaw.
    // A full beard needs the finer grid to grow its edge from.
    let bare = hair::bare_scalp(w);
    let (rounds, target) = match w.detail {
        Detail::Close if !bearded => (1, 4300),
        Detail::Close if bare => (2, 4300),
        Detail::Close => (2, 3700),
        Detail::Near => (2, 2300),
        Detail::Middle => (1, 1300),
        Detail::Far => (0, 260),
    };
    if rounds > 0 {
        cage.fit();
    }
    for _ in 0..rounds {
        cage = cage.smoothed();
    }
    // A small chin and a flat bridge crease the skin beside the mouth and the nose, and the
    // sun shows every crease.
    cage.relax(5 * rounds * rounds, |c| {
        let q = Vec2::new(c.cloth.x.abs(), c.cloth.y) * 1000.;
        let near = |x: f32, y: f32, wide: f32, high: f32| {
            step(
                1.,
                0.45,
                ((q - Vec2::new(x, y)) / Vec2::new(wide, high)).length(),
            )
        };
        let front = step(0.02, 0.05, c.seam);
        let chin = near(33., -8., 24., 30.) * step(-1.5, -4., c.second * 1000.);
        let corner = near(19., 80., 13., 17.) * step(-2.2, -4.5, c.trim * 1000.);
        let cheek = near(38., 30., 16., 24.);
        0.6 * front * chin.max(corner).max(cheek)
    });
    if bare {
        // Continue the forehead onto the same rounded surface that fits a
        // haircut. The cage's square dome is normally hidden under it.
        let scalp = super::scalp::Scalp::new(form);
        for c in &mut cage.points {
            let p = (c.p - at(Vec3::ZERO)) * 1000.;
            if p.y > 120. {
                c.p = c.p.lerp(at(scalp.on(p).0), step(120., 155., p.y));
            }
        }
    }
    let mut out = cage.piece();
    for c in &mut out.corners {
        c.open = mix(c.open, 1., 0.35);
        let p = (c.p - at(Vec3::ZERO)) * 1000.;
        // The neck goes with the collars round it.
        c.hold = HEAD.mix(form.trunk_hold(c.p), step(-42., -76., p.y));
        // It gives way under the hair.
        let mut behind = step(-28., -46., p.z) * step(78., 98., p.y);
        // Coarse hair cuts deeper.
        let deep = if bare {
            0.
        } else if w.detail == Detail::Far {
            behind = behind.max(step(24., 0., p.z) * step(92., 112., p.y));
            0.016
        } else {
            0.008
        };
        // The hollow of an ear is deeper than the cheek of a round face.
        let ear = bump(((p.y - 60.) / 26.).hypot((p.z + 8.) / 17.));
        c.p -= c.n * (deep * behind.max(step(158., 172., p.y)) + 0.0045 * ear);
    }
    let beard = if bearded {
        grown(w.detail, &mut out, form.sculpt.offset(18).max(0.))
    } else {
        Piece::default()
    };
    let whole = out.tris.len();
    if !bare {
        let covered = |p: Vec3| {
            let q = (p - at(Vec3::ZERO)) * 1000.;
            q.y > 172. || (q.y > 40. && q.z < -60.)
        };
        let corners = &out.corners;
        out.tris
            .retain(|t| !t.iter().all(|&i| covered(corners[i as usize].p)));
    }
    if hats::worn(w) {
        // One looks into a hood from the front, down to the shirt.
        let seen = |p: Vec3| {
            let front = hat == hats::HOOD && p.z > at(Vec3::Z * -45.).z;
            if front { -0.02 } else { f32::MIN }
        };
        out.under(&|p| hats::lining(hat, p), &|p| {
            hats::bare(hat, p).max(seen(p))
        });
        hats::deeper(w, &mut out);
    }
    if !face::free(w) {
        out.under(&|p| cover::away(w, p), &|p| cover::past(w, p));
    }
    // Eyes and mouth keep what the back of the head can spare.
    // What is left stays as fine.
    out.thin(target * out.tris.len() / whole, |p| {
        let q = (p - at(Vec3::ZERO)) * 1000.;
        // With a beard the second subdivision is thinned. Spend some of
        // the missing cap's triangles on the exposed silhouette.
        if bare && w.detail == Detail::Close && q.y > 120. {
            return 8.;
        }
        let x = q.x.abs();
        let eye = bump((Vec2::new(x, q.y) - Vec2::new(33., 74.)).length() / 34.);
        let mouth = bump((Vec2::new(x * 0.7, q.y) - Vec2::new(0., 9.)).length() / 24.);
        0.6 + step(55., 85., q.z) * (2. + 9. * eye.max(mouth))
    });
    // Leave the original coordinates available to the beard and skin fitting.
    for c in &mut out.corners {
        colour(c);
        c.cloth = skin_uv(c.cloth, c.seam);
    }
    if !eyewear::over_eyes(w) && w.detail.small() {
        lashes(form, &mut out);
    }
    out.add(beard);
    out.sized_head(form)
}

/// A full beard: the skin of the jaw once more, as far out as the hair is long.
/// `full` is how far the cheeks are filled by hand, 0 to 1.
fn grown(detail: Detail, skin: &mut Piece, full: f32) -> Piece {
    let mut out = skin.clone();
    let inside: Vec<f32> = (out.corners.iter_mut())
        .map(|c| {
            // On the middle face, mm.
            let q = c.cloth * 1000.;
            let z = (c.p.z - at(Vec3::ZERO).z) * 1000.;
            let x = q.x.abs();
            let cheek = mix(29., 9., step(20., 42., x)) + 76. * step(46., 71., x);
            let low = q.y + 20. + 40. * step(0., 60., z);
            let lips = -c.second * 1000. - 0.6;
            // Free of the middle of the upper lip and of the corners of the mouth.
            // As far as it is from the edge, which is steep before the ears.
            let steep = |a: f32, b: f32, by: f32| {
                let t = ((x - a) / (b - a)).clamp(0., 1.);
                6. * t * (1. - t) / (b - a) * by
            };
            let slope = steep(46., 71., 76.) - steep(20., 42., 20.);
            let cheek = (cheek - q.y) / (1. + slope * slope).sqrt();
            let inside = cheek.min(low).min(z + 7.).min(lips * 1.2);
            let clump = noise(Vec2::new(q.x * 0.13 + 9., q.y * 0.045 + 5.))
                + 0.5 * noise(Vec2::new(q.x * 0.29 + 3., q.y * 0.08 + 1.));
            let long = mix(5.5, 12.5, step(6., -30., q.y) * step(40., 90., z));
            // Locks that run together to their ends.
            let lock = (q.x * 0.42 + 2.2 * noise(Vec2::new(q.x * 0.05, q.y * 0.07))).sin();
            let clump = clump + 0.22 * lock * step(10., -14., q.y);
            // The moustache is narrow and as full.
            let lip = step(4., 12., q.y) * step(40., 32., x);
            let full = mix(step(0.5, 12., inside), step(-1., 3.5, inside), lip);
            let by_lip = step(24., 15., Vec2::new(x * 0.7, q.y - 9.).length());
            // Its edge is in the skin to where its hairs begin.
            let far =
                long * full * (0.62 + 0.5 * clump) - 2.5 * step(mix(3., 0.5, by_lip), -2.5, inside);
            c.p += (c.n * far + Vec3::NEG_Y * 0.35 * far.max(0.)) * 0.001;
            c.slot = Slot::Face;
            // The strands run down and to the chin.
            let around = q.x.atan2(z.max(-20.) + 25.) * 85.;
            let slant = 0.22 * q.y * (q.x / 14.).clamp(-1., 1.)
                + 2.5 * (noise(Vec2::new(q.x * 0.07, q.y * 0.05 + 20.)) - 0.5);
            // Short hairs, not one from the ear to the chin.
            c.cloth = Vec2::new(around + slant, q.y * 2.6) * 0.001;
            (c.second, c.loose, c.snow) = (-0.2, 0., 0.3);
            // Single hairs at its edge.
            c.trim = (mix(5., 3., lip) - inside) * 0.001;
            c.open = mix(0.62, 1., (clump * 1.1 - 0.35).clamp(0., 1.));
            inside
        })
        .collect();
    (out.tris).retain(|t| t.iter().any(|&i| inside[i as usize] > 0.));
    let target = match detail {
        Detail::Close => 1100,
        Detail::Near => 700,
        Detail::Middle => 240,
        Detail::Far => 110,
    };
    out.thin(target, |p| {
        let q = (p - at(Vec3::ZERO)) * 1000.;
        let lips = Vec2::new(q.x.abs() * 0.7, q.y - 9.).length();
        1. + 5. * bump(lips / 26.)
    });
    // Past the cheek one sees its edge from behind.
    let back: Vec<[u32; 3]> = (out.tris.iter())
        .filter(|_| detail.small())
        .filter(|t| {
            t.iter().all(|&i| {
                let c = &out.corners[i as usize];
                c.trim > -0.014 && c.p.x.abs() > 0.034 && c.p.y > at(Vec3::ZERO).y
            })
        })
        .copied()
        .collect();
    for [a, b, c] in back {
        let turned = [a, c, b].map(|i| {
            let mut c = out.corners[i as usize];
            (c.n, c.open) = (-c.n, 0.6);
            out.push(c)
        });
        out.tris.push(turned);
    }
    // The skin gives way under it, more under a coarse one and where round cheeks
    // would come through its flat places.
    let deep = if detail.small() { 0.004 } else { 0.010 } + 0.005 * full;
    for (c, inside) in skin.corners.iter_mut().zip(inside) {
        c.p -= c.n * deep * step(4., 9., inside);
    }
    out
}

/// The lashes of the upper lids as one dark wedge that is longer to the outside.
fn lashes(form: &Form, out: &mut Piece) {
    const STEPS: usize = 9;
    for side in SIDES {
        let line: Vec<Vec2> = (0..=STEPS)
            .map(|i| {
                // From the outer corner over the upper lid nearly to the inner one.
                let t = i as f32 / STEPS as f32 * 3.45;
                let (k, f) = (t as usize, t.fract());
                let at = |k: usize| Vec2::from(form.face.lid(LIDS[(k + 4).min(8) % 8]));
                let before = if k == 0 {
                    at(0) * 2. - at(1)
                } else {
                    at(k - 1)
                };
                let (a, b, c) = (at(k), at(k + 1), at(k + 2));
                // A round line through the points of the lid.
                a.lerp(b, f)
                    + ((b - before) * 0.5 * (1. - f) - (c - a) * 0.5 * f + (b - a) * (2. * f - 1.))
                        * f
                        * (1. - f)
            })
            .collect();
        let mut rows: Vec<[u32; 3]> = vec![];
        for (i, &p) in line.iter().enumerate() {
            let t = i as f32 / STEPS as f32;
            let long = mix(1.2, 2.6, form.face.lashes)
                * step(1.05, 0.55, t)
                * mix(1.25, 1., step(0., 0.3, t));
            let away = Vec2::new(mix(0.75, -0.15, step(0., 0.8, t)), 0.55) * long;
            let mut put = |p: Vec3, n: Vec3| {
                let mut c = point(form.face.moved(p) * Vec3::new(side, 1., 1.), Slot::Skin);
                (c.n, c.trim, c.open) = (n * Vec3::new(side, 1., 1.), 0.05, 0.6);
                c.cloth = Vec2::new(0., 0.2);
                out.push(c)
            };
            // Thin where it ends beside the nose.
            let full = step(1.05, 0.7, t);
            // At full opening the smoothed lid sits below this guide
            // curve. Let the lash meet it all the way across.
            let mut p = p;
            if form.face.eye_height > 1. {
                p.y *= 0.92;
            }
            let edge = on_eye(p.into(), 2.2);
            let low = on_eye([p.x * 0.99, p.y * mix(0.99, 0.93, full)], 0.9);
            let tip = edge + Vec3::new(away.x, away.y, long * 0.9);
            rows.push([
                put(
                    edge + Vec3::new(0., 0.2 + 0.7 * full, 0.05),
                    Vec3::new(0., 0.6, 0.8),
                ),
                put(tip, Vec3::Z),
                put(low, Vec3::new(0., -0.6, 0.8)),
            ]);
        }
        for r in rows.windows(2) {
            for k in 0..2 {
                let [a, b, c, d] = [r[0][k], r[0][k + 1], r[1][k + 1], r[1][k]];
                out.tris.extend([[a, b, c], [a, c, d]]);
            }
        }
    }
}

/// The balls of the eyes, as far as the lids leave them open.
pub fn eyes(w: &Wearer) -> Piece {
    let mut out = Piece::default();
    if eyewear::over_eyes(w) {
        return out;
    }
    // Scale the opening and its shading together. The iris stays round
    // even when the lids nearly meet or the eye is wide open.
    let height = w.form.face.eye_height;
    for side in SIDES {
        let mut cage = Cage::default();
        let mut last: Vec<u32> = vec![];
        let mut ways = vec![];
        // What the lids leave open and a little more. The iris is drawn on it.
        for size in [1.22, 0.75, 0.35] {
            let ring = (0..12).map(|k| {
                let (s, c) = (std::f32::consts::TAU * k as f32 / 12.).sin_cos();
                let at = [c * 13.2 * size, s * 6.6 * size];
                // Its edge is behind the lids.
                let p = on_eye(at, if size > 1. { -1.2 } else { 0. });
                let n = (p - BALL) / (ROUND * ROUND);
                ways.push((n * Vec3::new(side, height.recip(), 1.)).normalize());
                let p = w.form.face.moved(p);
                let mut c = point(p * Vec3::new(side, 1., 1.), Slot::Eye);
                c.cloth = Vec2::new(at[0] * side, at[1] * height) * 0.001;
                c.open = 1.;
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
        let mut ball = cage.piece();
        for (c, n) in ball.corners.iter_mut().zip(ways) {
            c.n = n;
        }
        out.add(ball);
    }
    out.sized_head(w.form)
}

/// Outline of an ear around its middle, from the front up and back: ahead, up, mm.
#[rustfmt::skip]
const EAR: [[f32; 2]; 12] = [
    [10., 3.], [11.5, 13.], [9.5, 23.], [2., 29.5], [-7.5, 29.], [-15., 22.], [-17.5, 9.], [-15., -4.], [-10., -16.], [-3.5, -25.],
    [4., -27.5], [9., -17.],
];
/// How large each ring of an ear is, how far out, and how much light it gets.
const RIM: [(f32, f32, f32); 8] = [
    (0.72, -5., 0.6),
    (0.92, 5., 0.7),
    (1.0, 10., 1.),
    (0.94, 12.5, 1.),
    (0.80, 9.0, 0.66),
    (0.62, 10.5, 0.95),
    (0.42, 5.0, 0.30),
    (0.20, 3.6, 0.10),
];

pub fn ears(w: &Wearer) -> Piece {
    let mut out = Piece::default();
    if hats::closed(w) || cover::whole(w) || w.detail == Detail::Far {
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
                let sunk = if n > 3 {
                    0.
                } else {
                    3.5 * step(1., 8., ahead) * step(16., -4., up)
                };
                let out = mix(out * 0.25 - sunk, out * 0.95, back) * mix(1., 0.45, lobe);
                let size = size * if n > 3 { mix(1., 0.6, lobe) } else { 1. };
                let mut c = point(
                    Vec3::new(
                        (73.0 - 0.28 * (52. - 62. - up * size).max(0.) + out) * side,
                        62. + up * size + if n > 4 { 1.5 } else { 0. },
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
        cage.close(&last);
        // Farther off an ear of 180 triangles is round enough.
        let round = w.detail.small();
        if round {
            cage = cage.smoothed();
        }
        let mut ear = cage.piece();
        if round {
            ear.thin(260, |_| 1.);
        }
        out.add(ear);
    }
    out.sized_head(w.form)
}

/// Where the skin is, mm, in column `k` of [`COLS`] at height `y`.
pub fn place(face: &Traits, k: usize, y: f32) -> Vec3 {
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
    face.moved(p) * Vec3::new(side, 1., 1.)
}
