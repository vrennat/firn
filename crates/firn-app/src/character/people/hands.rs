//! Gloves closed round the grips of the poles, and the grips with their straps.
//!
//! In the frame of a hand the wrist is at the origin, the fingers point down -Y, the
//! back of the hand looks along +X, away from the body, the thumb is on the +Z side and
//! the shaft runs along Z. The hand is one soft shape, a distance to its skin. Fingers,
//! thumb, back and cuff are tubes drawn over that shape, so that seams run along them
//! while folds, shading and joins come from the whole hand.
//!
//! Fingers and thumb hang from a bone of their own that turns with the pole, because a
//! wrist cannot follow it everywhere.

use super::body::{Hold, SIDES};
use super::field::{blend, limb, mix, step};
use super::material::Slot;
use super::sew::{Corner, Piece};
use super::{Detail, Wearer};
use crate::character::skeleton::{Bone, Skeleton, dquat_to_quat};
use crate::mesh::EDGE_RANGE;
use glam::{Quat, Vec2, Vec3};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// How a glove is cut.
pub struct Cut {
    /// How far the cuff reaches up the forearm, m.
    pub cuff: f32,
    /// Over the end of the sleeve, or under it.
    pub over: bool,
    /// Fingers together.
    pub mitten: bool,
    /// Pads over the knuckles.
    pub guard: bool,
}

/// Where the shaft passes.
const SHAFT: Vec2 = Vec2::new(0., -0.075);
/// The middle of the grip along it, where the bone of the pole is.
const MIDDLE: f32 = 0.02;
/// Radius of the grip under the fingers.
const GRIP: f32 = 0.0148;

type Cone = (Vec3, Vec3, f32, f32);

/// A finger lies in a plane across the shaft. The fingers of a mitten are one wide one.
struct Finger {
    z: f32,
    /// Half its width.
    wide: f32,
    /// Places in the plane and radius, from the hand to the tip.
    line: Vec<(Vec2, f32)>,
}

impl Finger {
    /// Half its width where it is `r` thick: the tip is narrower.
    fn half(&self, r: f32) -> f32 {
        self.wide * (r / 0.0115).min(1.)
    }
}

struct Shape {
    gripping: bool,
    palm: Vec<Cone>,
    fingers: Vec<Finger>,
    thumb: Vec<(Vec3, f32)>,
}

/// A smooth line through points with a radius each, `n` pieces between two of them.
fn smooth<const N: usize>(points: [(Vec3, f32); N], n: usize) -> Vec<(Vec3, f32)> {
    let at = |i: isize| {
        let (p, r) = points[i.clamp(0, N as isize - 1) as usize];
        p.extend(r)
    };
    (0..=(N - 1) * n)
        .map(|k| {
            let (i, t) = ((k / n) as isize, (k % n) as f32 / n as f32);
            let [a, b, c, d] = [-1, 0, 1, 2].map(|j| at(i + j));
            let v = b
                + ((c - a) + ((a * 2. - b * 5. + c * 4. - d) + (b * 3. - a - c * 3. + d) * t) * t)
                    * (t * 0.5);
            (v.truncate(), v.w)
        })
        .collect()
}

impl Shape {
    fn new(mitten: bool) -> Self {
        // Round the shaft: 0 degrees on the back of the hand, a quarter turn on the side
        // that points away from the arm.
        let round = |deg: f32, r: f32| {
            let (s, c) = deg.to_radians().sin_cos();
            SHAFT + Vec2::new(r * c, -r * s)
        };
        // From the index finger: middle, half width, thickness, turn of the tip in
        // degrees, how far the knuckle lies back and how high the hand is there.
        let all = [
            (0.0510, 0.0129, 1.00, -6., 0.0000, -0.0010),
            (0.0254, 0.0129, 1.03, 0., -0.0020, 0.0010),
            (-0.0001, 0.0126, 0.99, 3., 0.0005, 0.),
            (-0.0243, 0.0116, 0.90, 7., 0.0055, -0.0030),
        ];
        let finger = |(z, wide, thick, turn, back, high): (f32, f32, f32, f32, f32, f32)| {
            let line = [
                (-66., 0.0385, 0.0173),
                (-37., 0.0345, 0.0178),
                (4., 0.0280, 0.0121),
                (48., 0.0322, 0.0131),
                (90., 0.0268, 0.0118),
                (127., 0.0286, 0.0121),
                (168., 0.0258, 0.0114),
                (213., 0.0262, 0.0106),
            ]
            .map(|(deg, r, thin)| {
                let shift = Vec2::new(high, back) * step(40., -30., deg);
                let r = r - (1. - thick) * 0.012;
                let p = round(deg + turn * step(0., 120., deg), r) + shift;
                (p.extend(z), thin * thick)
            });
            let line = smooth(line, 3);
            Finger {
                z,
                wide,
                line: (line.into_iter()).map(|(p, r)| (p.truncate(), r)).collect(),
            }
        };
        let mut palm: Vec<Cone> = (all.iter())
            .map(|&(z, _, thick, _, back, high)| {
                let knuckle = round(-37., 0.0385) + Vec2::new(high, back);
                (
                    Vec3::new(0.004, 0.006, 0.010 + z * 0.44),
                    knuckle.extend(z * 0.98),
                    0.0212,
                    0.0130 * thick,
                )
            })
            .collect();
        palm.extend([
            // Ball of the thumb and heel of the hand.
            (
                Vec3::new(-0.005, -0.004, 0.024),
                Vec3::new(-0.011, -0.033, 0.044),
                0.0190,
                0.0175,
            ),
            (
                Vec3::new(-0.003, -0.004, -0.011),
                Vec3::new(-0.002, -0.036, -0.021),
                0.0190,
                0.0172,
            ),
            (
                Vec3::new(-0.010, -0.012, 0.004),
                Vec3::new(-0.013, -0.038, 0.020),
                0.0170,
                0.0185,
            ),
            // Between thumb and index finger, on the grip.
            (
                Vec3::new(0.004, -0.030, 0.046),
                Vec3::new(0.011, -0.052, 0.0575),
                0.0165,
                0.0120,
            ),
            // On into the sleeve.
            (
                Vec3::new(0.001, 0.090, 0.007),
                Vec3::new(0.001, 0.008, 0.009),
                0.0300,
                0.0270,
            ),
        ]);
        let fingers = if mitten {
            let mut one = finger((0.0135, 0.0500, 1.08, 0., 0., 0.));
            one.line.iter_mut().for_each(|(_, r)| *r *= 1.06);
            vec![one]
        } else {
            all.map(finger).into()
        };
        let thumb = smooth(
            [
                (Vec3::new(-0.001, -0.008, 0.028), 0.0180),
                (Vec3::new(-0.0150, -0.0290, 0.0520), 0.0180),
                (Vec3::new(-0.0275, -0.0470, 0.0655), 0.0157),
                (Vec3::new(-0.0370, -0.0670, 0.0690), 0.0153),
                (Vec3::new(-0.0410, -0.0860, 0.0620), 0.0138),
                (Vec3::new(-0.0380, -0.1015, 0.0535), 0.0118),
            ],
            3,
        );
        Self {
            gripping: true,
            palm,
            fingers,
            thumb,
        }
    }

    /// The palm fills back out where the handle used to be. The fingers
    /// still curl slightly towards it, with the little finger curling most.
    fn release(&mut self) {
        self.gripping = false;
        self.palm.push((
            Vec3::new(0., -0.034, 0.013),
            Vec3::new(0.013, -0.066, 0.013),
            0.026,
            0.020,
        ));
        if let [mitten] = self.fingers.as_mut_slice() {
            // The shared padding spans the knuckles. Let it bend in one
            // shallow arc instead of unrolling it from around the shaft.
            let line = [
                (0.006, -0.026, 0.024),
                (0.010, -0.054, 0.025),
                (0.013, -0.079, 0.022),
                (0.011, -0.105, 0.019),
                (0.004, -0.128, 0.017),
                (-0.008, -0.146, 0.014),
            ]
            .map(|(x, y, r)| (Vec3::new(x, y, mitten.z), r));
            mitten.line = smooth(line, 3)
                .into_iter()
                .map(|(p, r)| (p.truncate(), r))
                .collect();
            self.thumb = smooth(
                [
                    (Vec3::new(-0.001, -0.008, 0.028), 0.018),
                    (Vec3::new(-0.010, -0.029, 0.051), 0.020),
                    (Vec3::new(-0.015, -0.052, 0.062), 0.019),
                    (Vec3::new(-0.017, -0.072, 0.071), 0.018),
                    (Vec3::new(-0.017, -0.091, 0.076), 0.016),
                    (Vec3::new(-0.014, -0.105, 0.079), 0.013),
                ],
                3,
            );
            return;
        }
        // Unhook the thumb too. Its tip rests alongside the index finger.
        for (p, _) in &mut self.thumb {
            let tip = step(0.028, 0.095, -p.y);
            p.x = mix(p.x, -0.009, tip);
            p.y -= 0.013 * tip;
            p.z = mix(p.z, 0.080, tip);
        }
        for finger in &mut self.fingers {
            let curl = step(0.05, -0.025, finger.z);
            let span = (finger.line.len() - 1) as f32;
            let mut last = finger.line[0].0;
            let mut tip = last;
            for (i, (at, _)) in finger.line.iter_mut().enumerate().skip(1) {
                let segment = *at - last;
                last = *at;
                let t = i as f32 / span;
                // Unfold at the knuckle first. Leave the base of the
                // finger and the union with the palm intact.
                let free = step(0.23, 0.53, t);
                let bend = -0.10 - (0.52 + curl * 0.40) * step(0.40, 0.94, t);
                let open = Vec2::new(bend.sin(), -bend.cos());
                let axis = segment.normalize_or_zero().lerp(open, free);
                let length = segment.length() * (1. - free * (0.15 + 0.11 * curl));
                tip += length * axis.normalize_or(open);
                *at = tip;
            }
        }
    }

    fn palm(&self, p: Vec3) -> f32 {
        (self.palm.iter()).fold(f32::MAX, |d, &(a, b, ra, rb)| {
            blend(d.min(1.), limb(p, a, b, ra, rb), 0.012)
        })
    }

    fn finger(&self, f: &Finger, p: Vec3) -> f32 {
        let off = (p.z - f.z).abs();
        let mut best = (f32::MAX, 0., 0.);
        for pair in f.line.windows(2) {
            let ((a, ra), (b, rb)) = (pair[0], pair[1]);
            let (q, along) = (p.truncate() - a, b - a);
            let t = (q.dot(along) / along.length_squared()).clamp(0., 1.);
            let (far, r) = ((q - along * t).length(), mix(ra, rb, t));
            if far - r < best.0 {
                best = (far - r, far, r);
            }
        }
        // Squarish across, so that fingers lie flat against each other.
        let (_, far, r) = best;
        let side = (off - f.half(r) + r).max(0.);
        (far.powf(2.7) + side.powf(2.7)).powf(1. / 2.7) - r
    }

    /// Distance to the skin of the hand, below zero inside.
    fn at(&self, p: Vec3) -> f32 {
        let palm = self.palm(p);
        let thumb = (self.thumb.windows(2)).fold(1., |d: f32, w| {
            blend(d, limb(p, w[0].0, w[1].0, w[0].1, w[1].1), 0.004)
        });
        let hand = blend(palm, thumb, mix(0.0015, 0.015, step(-0.066, -0.030, p.y)));
        let fingers = (self.fingers.iter()).fold(1., |d: f32, f| {
            // Too far off to matter.
            if (p.z - f.z).abs() - f.wide > d + 0.003 {
                return d;
            }
            blend(d, self.finger(f, p), 0.0016)
        });
        blend(hand, fingers, mix(0.0015, 0.010, step(0.002, 0.024, p.x)))
    }

    fn slope(&self, p: Vec3, gap: f32) -> Vec3 {
        let at = |v: Vec3| v * self.at(p + v * gap);
        let sum = at(Vec3::new(1., -1., -1.))
            + at(Vec3::new(-1., -1., 1.))
            + at(Vec3::new(-1., 1., -1.))
            + at(Vec3::ONE);
        sum.normalize_or(Vec3::X)
    }

    /// Moves a point that is near the skin onto it and shades it there. Points deeper
    /// inside stay where they are and are never seen.
    fn settle(&self, mut p: Vec3) -> Spot {
        let mut d = self.at(p);
        for _ in 0..2 {
            p -= self.slope(p, 0.0008) * d * step(-0.0085, -0.0050, d);
            d = self.at(p);
        }
        let n = self.slope(p, 0.0012);
        Spot {
            open: self.open(p, n),
            hidden: d < -0.0030,
            ..Spot::new(p, n)
        }
    }

    /// The skin of the palm and the back seen from the middle of the hand: 0 is the
    /// back, a quarter turn the thumb.
    fn ring(&self, y: f32, angle: f32) -> Vec3 {
        let deep = step(-0.02, -0.065, y);
        let middle = Vec3::new(mix(0.002, 0.024, deep), y, mix(0.010, 0.014, deep));
        let way = Vec3::new(angle.cos(), 0., angle.sin());
        let mut far = 0.075;
        for _ in 0..24 {
            far -= self.palm(middle + way * far).max(-0.002) * 0.9;
            if far < 0.001 {
                return middle;
            }
        }
        middle + way * far
    }

    /// Light that reaches the skin at `p` past fingers, thumb and grip.
    fn open(&self, p: Vec3, n: Vec3) -> f32 {
        let free = |far: f32| {
            let q = p + n * far;
            let grip = (q.truncate() - SHAFT).length() - GRIP;
            let hand = self.at(q);
            let space = if self.gripping { hand.min(grip) } else { hand };
            (space / far).clamp(0., 1.)
        };
        (0.18 + 0.36 * free(0.005) + 0.46 * free(0.018)).min(1.)
    }
}

/// A point of a glove, a grip or a strap.
#[derive(Clone, Copy)]
struct Spot {
    p: Vec3,
    n: Vec3,
    cloth: Vec2,
    second: f32,
    trim: f32,
    seam: f32,
    crease: f32,
    snow: f32,
    open: f32,
    /// Shares of forearm, hand and fingers.
    hold: [f32; 3],
    hidden: bool,
}

impl Spot {
    fn new(p: Vec3, n: Vec3) -> Self {
        Self {
            p,
            n,
            cloth: Vec2::ZERO,
            second: -EDGE_RANGE,
            trim: -EDGE_RANGE,
            seam: EDGE_RANGE,
            crease: 0.,
            snow: 0.75,
            open: 1.,
            hold: [0., 1., 0.],
            hidden: false,
        }
    }
}

/// Rows of points. The last of a row may lie on the first.
#[derive(Default)]
struct Net {
    spots: Vec<Spot>,
    cols: usize,
}

impl Net {
    fn rows(&self) -> usize {
        self.spots.len() / self.cols
    }

    /// Makes the normals from the points themselves.
    fn shade(mut self, closed: bool) -> Self {
        let (rows, cols) = (self.rows(), self.cols);
        let at = |r: usize, c: usize| self.spots[r * cols + c].p;
        let n: Vec<_> = (0..rows * cols)
            .map(|i| {
                let (r, c) = (i / cols, i % cols);
                let down = at((r + 1).min(rows - 1), c) - at(r.saturating_sub(1), c);
                let next = if c + 1 < cols {
                    at(r, c + 1)
                } else if closed {
                    at(r, 1)
                } else {
                    at(r, c)
                };
                let last = if c > 0 {
                    at(r, c - 1)
                } else if closed {
                    at(r, cols - 2)
                } else {
                    at(r, c)
                };
                (next - last).cross(down).normalize_or(Vec3::X)
            })
            .collect();
        (self.spots.iter_mut().zip(n)).for_each(|(s, n)| s.n = n);
        self
    }
}

/// Makes the hands of one skier.
pub struct Hands<'a> {
    skeleton: &'a Skeleton,
    /// Size of the hands against those of the 1.80 m skier.
    size: f32,
    detail: Detail,
}

/// Angle of a column of a finger: closer together on its back than on the grip.
fn around(col: usize, cols: usize) -> f32 {
    let a = TAU * col as f32 / cols as f32;
    a - 0.5 * a.sin()
}

/// How far a place turns with the fingers and not with the wrist.
fn fist(p: Vec3) -> f32 {
    step(-0.030, -0.078, p.y)
}

/// What of a place between forearm and fingers turns with either and with the hand.
fn hold(p: Vec3) -> [f32; 3] {
    let (arm, f) = (step(-0.014, 0.034, p.y), fist(p));
    [arm, (1. - arm) * (1. - f), f]
}

/// How many rows of a tube close its end.
fn tip_rows(rows: usize) -> usize {
    (rows / 5).max(2)
}

/// What moves a piece.
#[derive(Clone, Copy)]
enum On {
    Hand,
    Pole,
}

/// Bones of the forearm, the hand and the fingers.
const BONES: [[Bone; 3]; 2] = [
    [Bone::ForearmL, Bone::HandL, Bone::FistL],
    [Bone::ForearmR, Bone::HandR, Bone::FistR],
];

impl<'a> Hands<'a> {
    pub fn of(w: &Wearer<'a>) -> Self {
        Self {
            skeleton: w.skeleton,
            size: w.form.small,
            detail: w.detail,
        }
    }

    /// Rows or columns at this level of detail.
    fn n(&self, close: usize) -> usize {
        match self.detail {
            Detail::Close => close,
            Detail::Near => (close * 5 / 9).max(5),
            Detail::Middle => (close * 3 / 9).max(4),
            Detail::Far => (close * 2 / 9).max(3),
        }
    }

    /// Adds a net of the left hand to both sides. `slot(row, col)` tells what each face
    /// is made of, `None` leaves it out.
    fn add(
        &self,
        piece: &mut Piece,
        net: &Net,
        on: On,
        slot: impl Fn(usize, usize) -> Option<Slot>,
    ) {
        for (side, bones) in BONES.into_iter().enumerate() {
            let (origin, turn, bones) = match on {
                On::Hand => {
                    let bind = self.skeleton.bind[bones[1].idx()];
                    (bind.p.as_vec3(), dquat_to_quat(bind.q), bones)
                }
                // Hangs down -Y in the bind pose.
                On::Pole => {
                    let pole = [Bone::PoleL, Bone::PoleR][side];
                    let turn = Quat::from_rotation_x(-FRAC_PI_2);
                    let grip = turn * SHAFT.extend(MIDDLE) * self.size;
                    let origin = self.skeleton.bind[pole.idx()].p.as_vec3() - grip;
                    (origin, turn, [pole; 3])
                }
            };
            let out = Vec3::new(SIDES[side], 1., 1.);
            // Places in the piece of each point, one for each stuff that meets there.
            let mut made: Vec<Vec<(u8, u32)>> = vec![vec![]; net.spots.len()];
            for r in 0..net.rows() - 1 {
                for c in 0..net.cols - 1 {
                    let Some(slot) = slot(r, c) else { continue };
                    let i = r * net.cols + c;
                    let q = [i, i + 1, i + net.cols + 1, i + net.cols];
                    if q.iter().all(|&i| net.spots[i].hidden) {
                        continue;
                    }
                    let [a, b, c, d] = q.map(|i| {
                        if let Some(&(_, id)) = made[i].iter().find(|m| m.0 == slot as u8) {
                            return id;
                        }
                        let s = &net.spots[i];
                        let id = piece.push(Corner {
                            p: origin + turn * (s.p * out * self.size),
                            n: turn * (s.n * out),
                            cloth: s.cloth,
                            second: s.second,
                            trim: s.trim,
                            seam: s.seam,
                            loose: s.crease,
                            open: s.open,
                            snow: s.snow,
                            slot,
                            hold: Hold::of(&std::array::from_fn::<_, 3, _>(|k| {
                                (bones[k], s.hold[k])
                            })),
                        });
                        made[i].push((slot as u8, id));
                        id
                    });
                    let at = |i: usize| net.spots[i].p;
                    // Quads bend along their shorter diagonal.
                    let short =
                        at(q[0]).distance_squared(at(q[2])) <= at(q[1]).distance_squared(at(q[3]));
                    let faces = if short {
                        [[a, b, c], [a, c, d]]
                    } else {
                        [[a, b, d], [b, c, d]]
                    };
                    // Closed ends have faces without an area.
                    piece.tris.extend(faces.into_iter().filter(|face| {
                        let [a, b, c] = face.map(|i| piece.corners[i as usize].p);
                        a != b && b != c && c != a
                    }));
                }
            }
        }
    }

    /// A tube along `line`, drawn onto the hand and closed at its end. `side` is a quarter
    /// turn from the middle of its back, `half(r)` its size that way. `spot` finishes a
    /// point from its angle and way from the start.
    fn tube(
        &self,
        hand: &Shape,
        line: &[(Vec3, f32)],
        [rows, cols]: [usize; 2],
        side: Vec3,
        half: impl Fn(f32) -> f32,
        spot: impl Fn(Spot, f32, f32) -> Spot,
    ) -> Net {
        let mut far = vec![0.; line.len()];
        for i in 1..line.len() {
            far[i] = far[i - 1] + line[i].0.distance(line[i - 1].0);
        }
        let whole = far[line.len() - 1];
        let end = line[line.len() - 1].1;
        // The round end takes the last rows.
        let tip = tip_rows(rows);
        let mut net = Net {
            spots: Vec::with_capacity(rows * (cols + 1)),
            cols: cols + 1,
        };
        for r in 0..rows {
            let along = if r + tip < rows {
                whole * r as f32 / (rows - tip - 1) as f32
            } else {
                let a = (r + tip + 1 - rows) as f32 / tip as f32 * FRAC_PI_2;
                whole + end * a.sin()
            };
            let i = (1..line.len() - 1)
                .find(|&i| along < far[i])
                .unwrap_or(line.len() - 1);
            let t = (along - far[i - 1]) / (far[i] - far[i - 1]);
            let ahead = (line[i].0 - line[i - 1].0).normalize();
            let p = line[i - 1].0 + ahead * (far[i] - far[i - 1]) * t;
            let over = ((along - whole) / end).clamp(0., 1.);
            let r = mix(line[i - 1].1, line[i].1, t.min(1.)) * (1. - over * over).sqrt();
            let side = (side - ahead * side.dot(ahead)).normalize();
            let (up, broad) = (side.cross(ahead), half(r));
            for c in 0..=cols {
                let a = around(c, cols);
                let (s, c) = a.sin_cos();
                let square = |v: f32| v.signum() * v.abs().powf(0.74);
                let mut base = hand.settle(p + up * r * square(c) + side * broad * square(s));
                base.cloth = Vec2::new(a * end, along);
                // Bends, where the leather creases.
                net.spots
                    .push(spot(base, (a + PI).rem_euclid(TAU) - PI, along));
            }
        }
        net
    }

    /// Both gloves. `sleeve` is the radius of the sleeve, m, at a distance up the arm.
    pub fn gloves(&self, cut: &Cut, sleeve: impl Fn(f32) -> f32, relaxed: bool) -> Piece {
        let mut piece = Piece::default();
        // From far off nobody can count the fingers.
        let mitten = cut.mitten || self.detail == Detail::Far;
        let mut hand = Shape::new(mitten);
        if relaxed {
            hand.release();
        }
        // Fingers: cloth on the back, leather between them, inside and over the tips.
        let cols = self.n(12).next_multiple_of(4);
        // The last column of the cloth on each side of the middle.
        let edge = if mitten { cols / 3 } else { cols / 4 };
        let corner = around(edge, cols);
        for (i, finger) in hand.fingers.iter().enumerate() {
            let line: Vec<_> = (finger.line.iter())
                .map(|&(p, r)| (p.extend(finger.z), r))
                .collect();
            let rows = self.n(19).max(7);
            let whole: f32 = line.windows(2).map(|w| w[0].0.distance(w[1].0)).sum();
            // The leather over the tip begins with a row.
            let straight = rows - tip_rows(rows) - 1;
            let cap = (straight * 7).div_ceil(10);
            let net = self.tube(
                &hand,
                &line,
                [rows, cols],
                Vec3::Z,
                |r| finger.half(r),
                |mut s, a, along| {
                    let f = fist(s.p);
                    s.hold = [0., 1. - f, f];
                    // The stitches run on the back.
                    s.seam = (corner - a.abs()) * 0.0135;
                    s.crease = 0.10 + 0.25 * step(0.012, 0., (along - whole * 0.44).abs());
                    s.cloth.x += i as f32 * 0.11;
                    if cut.guard {
                        // A pad on the first joint.
                        let pad = 0.0075 - (along - 0.026).abs() * 0.6 - 0.35 * a.abs() * 0.0125;
                        s.second = pad;
                    }
                    s
                },
            );
            let inner = |r: usize, c: usize| {
                let q = net.spots[r * net.cols + c].p.truncate() - SHAFT;
                hand.gripping && q.length() < GRIP + 0.0035
            };
            self.add(&mut piece, &net, On::Hand, |r, c| {
                // The grip hides what lies on it.
                if inner(r, c) && inner(r + 1, c) && inner(r, c + 1) && inner(r + 1, c + 1) {
                    return None;
                }
                let back = c < edge || c >= cols - edge;
                Some(if back && r < cap {
                    Slot::Gloves
                } else {
                    Slot::Palm
                })
            });
        }
        let thumb = self.tube(
            &hand,
            &hand.thumb,
            [self.n(14).max(4), self.n(12).next_multiple_of(4)],
            Vec3::new(0., 0.3, -1.),
            |r| r,
            |mut s, a, along| {
                let f = step(-0.028, -0.066, s.p.y);
                s.hold = [0., 1. - f, f];
                // It grows out of the ball of the hand.
                s.p -= s.n * 0.0008 * step(0.034, 0.024, along);
                s.seam = (a.abs() - corner) * 0.014;
                s.crease = 0.12 + 0.35 * step(0.014, 0., (along - 0.064).abs());
                s
            },
        );
        self.add(&mut piece, &thumb, On::Hand, |_, _| Some(Slot::Palm));

        // Palm and back of the hand.
        let (rows, cols) = (self.n(10), self.n(24).next_multiple_of(8));
        let mut net = Net {
            spots: vec![],
            cols: cols + 1,
        };
        for r in 0..rows {
            let y = mix(0.008, -0.058, r as f32 / (rows - 1) as f32);
            for c in 0..=cols {
                let a = TAU * (c as f32 / cols as f32 - 0.375);
                // The leather keeps to the thumb side of the first knuckle.
                let bend = (1. - (a - TAU * 0.125).abs() / FRAC_PI_2).max(0.);
                let mut s = hand.settle(hand.ring(y, a + 0.6 * bend * step(-0.02, -0.055, y)));
                let p = s.p;
                // The fingers cover the last of it.
                s.p -= s.n * 0.0036 * step(-0.037, -0.049, y);
                s.cloth = Vec2::new(a * 0.042, y);
                s.crease = 0.14;
                // Leather from the thumb round the palm, a padded panel on the back.
                // Both run below zero on the far side of their seam.
                let side = (TAU * 0.125 - a).min(a + TAU * 0.25) * 0.042;
                let panel = Vec2::new(p.z - 0.010, (p.y + 0.020) * 1.25).length() - 0.0265;
                let seam = if mitten { side } else { side.min(panel) };
                // They end before the fingers begin.
                s.seam = seam + 0.03 * step(-0.030, -0.042, p.y);
                if cut.guard && side > 0. {
                    s.second = -panel;
                }
                s.hold = hold(p);
                net.spots.push(s);
            }
        }
        if relaxed {
            // The grip used to cover the crease where the palm ends.
            // Roll the exposed leather over the knuckles into the fingers.
            let edge = net.spots.len() - net.cols;
            let knuckle = Vec3::new(0.023, -0.071, 0.013);
            for t in [0.38, 0.72, 1.] {
                for i in edge..edge + net.cols {
                    let mut s = net.spots[i];
                    s.p = s.p.lerp(knuckle, t);
                    s.p.y -= 0.009 * (t * PI).sin();
                    s.n = s.n.lerp(Vec3::NEG_Y, t).normalize_or(Vec3::NEG_Y);
                    s.open = hand.open(s.p, s.n);
                    s.hidden = false;
                    s.hold = hold(s.p);
                    net.spots.push(s);
                }
            }
        }
        self.add(&mut piece, &net, On::Hand, |_, c| {
            let back = c >= cols / 8 && c < cols / 2;
            Some(if back { Slot::Gloves } else { Slot::Palm })
        });
        self.cuff(&mut piece, cut, &hand, &net.spots[..=cols], sleeve);
        piece
    }

    fn cuff(
        &self,
        piece: &mut Piece,
        cut: &Cut,
        hand: &Shape,
        wrist: &[Spot],
        sleeve: impl Fn(f32) -> f32,
    ) {
        let cols = wrist.len() - 1;
        // Up the arm from the wrist, how far it is on its way from the hand to the size of
        // the sleeve, and out from there.
        let end = cut.cuff;
        let on = |t: f32| mix(0.026, end, t);
        let mut rows = vec![(0.0095, 0., 0.0024)];
        if self.detail == Detail::Close {
            rows.extend([
                (0.012, 0., 0.0032),
                (0.020, 0.10, 0.0004),
                (0.026, 0.20, 0.0014),
                (on(0.12), 0.42, 0.0036),
                (on(0.28), 0.70, 0.0046),
                (on(0.50), 0.92, 0.0040),
                (on(0.75), 1.00, 0.0022),
            ]);
        } else {
            rows.extend([(0.022, 0.12, 0.0008), (on(0.35), 0.78, 0.0044)]);
        }
        rows.push((end - 0.003, 1., 0.0010));
        if self.detail.small() {
            // The rim turns in.
            rows.extend([(end, 1., -0.0008), (end - 0.001, 1., -0.0040)]);
        }
        if self.detail == Detail::Close {
            rows.push((end - 0.030, 1., -0.0075));
        }
        let mut net = Net {
            spots: vec![],
            cols: cols + 1,
        };
        // The leather and cuff share their last row, including the way
        // it bends. We go up the arm now, so go round it the other way.
        for spot in wrist.iter().rev() {
            let mut s = Spot::new(spot.p, spot.n);
            s.hold = spot.hold;
            s.cloth = spot.cloth;
            s.seam = 0.;
            net.spots.push(s);
        }
        for &(y, wide, out) in &rows {
            let arm = if cut.over {
                sleeve(y) / self.size + 0.0060
            } else {
                sleeve(y) / self.size - 0.0085
            };
            for c in 0..=cols {
                let a = TAU * (0.625 - c as f32 / cols as f32);
                let tight = hand.ring(y.min(0.03), a);
                let loose = Vec3::new(a.cos() * 0.96, 0., a.sin() * 1.03) * arm;
                let p = tight.with_y(0.).lerp(loose, wide);
                let p = (p + p.normalize() * out).with_y(y);
                let mut s = Spot::new(p, Vec3::X);
                s.cloth = Vec2::new(a * 0.05, y);
                s.trim = y - end + 0.009;
                s.seam = (y - end + 0.009).abs().min((y - 0.020).abs());
                s.crease = 0.28;
                s.snow = 0.9;
                s.open = if out < -0.002 {
                    0.25
                } else {
                    mix(0.6, 1., step(0., 0.05, y))
                };
                let share = step(-0.014, 0.034, y);
                s.hold = [share, 1. - share, 0.];
                net.spots.push(s);
            }
        }
        self.add(piece, &net.shade(true), On::Hand, |_, _| Some(Slot::Gloves));
    }

    /// Grips in the hands, with straps round the wrists.
    pub fn grips(&self, strap: bool) -> Piece {
        let mut piece = Piece::default();
        let cols = self.n(16);
        // Along the pole from the middle of the grip, and the radius there.
        let mut rows = vec![(-0.0748, 0.0002), (-0.0738, 0.0090), (-0.0690, 0.0162)];
        if self.detail == Detail::Close {
            rows.extend([(-0.0640, 0.0174), (-0.0585, 0.0172)]);
        }
        rows.extend([(-0.0480, 0.0154), (0.0480, 0.0146)]);
        if self.detail.small() {
            rows.push((0.0560, 0.0150));
        }
        rows.extend([(0.0600, 0.0135), (0.0630, 0.0070)]);
        let hand = Shape::new(false);
        let mut net = Net {
            spots: vec![],
            cols: cols + 1,
        };
        for &(down, r) in &rows {
            for c in 0..=cols {
                let (s, co) = (TAU * c as f32 / cols as f32).sin_cos();
                let p = Vec3::new(SHAFT.x + r * co, SHAFT.y - r * s, MIDDLE - down);
                let mut spot = Spot::new(p, Vec3::X);
                spot.cloth = Vec2::new(c as f32 * 0.005, down);
                spot.trim = -0.0685 - down;
                spot.seam = (down + 0.0685).abs();
                spot.snow = 0.15;
                net.spots.push(spot);
            }
        }
        let mut net = net.shade(true);
        for s in &mut net.spots {
            s.open = 0.25 + 0.75 * (hand.at(s.p + s.n * 0.012) / 0.012).clamp(0., 1.);
        }
        self.add(&mut piece, &net, On::Pole, |_, _| Some(Slot::PoleGrip));
        if strap && self.detail.small() {
            self.strap(&mut piece, &hand);
        }
        piece
    }

    /// A strap out of the head of the grip, over the back of the hand, round under the
    /// wrist and up the palm.
    fn strap(&self, piece: &mut Piece, hand: &Shape) {
        let path = [
            Vec3::new(0.000, -0.0640, 0.0805),
            Vec3::new(0.004, -0.0510, 0.0785),
            Vec3::new(0.016, -0.0370, 0.0670),
            Vec3::new(0.032, -0.0220, 0.0480),
            Vec3::new(0.036, -0.0080, 0.0260),
            Vec3::new(0.034, 0.0030, 0.0040),
            Vec3::new(0.022, 0.0090, -0.0220),
            Vec3::new(0.000, 0.0100, -0.0330),
            Vec3::new(-0.024, 0.0070, -0.0220),
            Vec3::new(-0.034, -0.0010, 0.0040),
            Vec3::new(-0.036, -0.0140, 0.0200),
            Vec3::new(-0.034, -0.0320, 0.0270),
            Vec3::new(-0.028, -0.0480, 0.0320),
            Vec3::new(-0.014, -0.0640, 0.0340),
        ];
        let n = if self.detail == Detail::Close { 3 } else { 1 };
        let path = smooth(path.map(|p| (p, 0.)), n);
        // Fewer places follow the hand less closely.
        let spare = [0.0016, 0.0006][usize::from(self.detail == Detail::Close)];
        let mut net = Net {
            spots: vec![],
            cols: 4,
        };
        let mut along = 0.;
        for (i, &(p, _)) in path.iter().enumerate() {
            let last = path[i.saturating_sub(1)].0;
            let ahead = path[(i + 1).min(path.len() - 1)].0 - last;
            along += p.distance(last);
            // Both ends belong to the grip, the rest lies on the hand.
            let way = i as f32 / n as f32;
            let lies = step(0.6, 1.8, way) * step(12.8, 11.6, way);
            let out = Vec3::new(0.1, 0.5, 1.).lerp(hand.slope(p, 0.0060), step(0.5, 2., way));
            let side = ahead.cross(out).normalize_or(Vec3::Z);
            let wide = mix(0.012, 0.019, lies);
            for (across, high) in [
                (-1., -0.0038),
                (-0.97, 0.0013),
                (0.97, 0.0013),
                (1., -0.0038),
            ] {
                let from = p + side * across * wide * 0.5;
                let mut on = from;
                for _ in 0..4 {
                    // Over the wrist there is the cuff.
                    let gap = spare + 0.0028 * step(0.006, 0.011, on.y);
                    on -= hand.slope(on, 0.0040) * (hand.at(on) - gap);
                }
                let q = from.lerp(on, lies) + out * high;
                let mut s = Spot::new(q, (out + side * across * 0.35).normalize());
                s.cloth = Vec2::new(across * wide * 0.5, along);
                s.seam = (1. - across.abs()) * wide * 0.5 + 0.0012;
                s.second = 0.1;
                // It turns with the glove under it, and its ends with the grip.
                let [arm, wrist, f] = hold(q);
                s.hold = [arm * lies, wrist * lies, mix(1., f, lies)];
                s.snow = 0.5;
                net.spots.push(s);
            }
        }
        self.add(piece, &net, On::Hand, |_, _| Some(Slot::PoleGrip));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_mitten_stays_padded_across_the_knuckles() {
        let mut hand = Shape::new(true);
        hand.release();
        // Three lines through the padding from the palm into the fingers.
        // A crease left by the shaft pinches the mitten in two in profile.
        for z in [-0.014, 0.013, 0.041] {
            for mm in (50..=120).step_by(5) {
                let p = Vec3::new(0.009, -0.001 * mm as f32, z);
                assert!(hand.at(p) < -0.010, "{p:?} depth {}", -hand.at(p));
            }
        }
    }

    #[test]
    fn the_thumb_unhooks_when_the_glove_opens() {
        for mitten in [false, true] {
            let mut hand = Shape::new(mitten);
            let held = hand.thumb.last().unwrap().0;
            hand.release();
            let &(tip, radius) = hand.thumb.last().unwrap();
            // Alongside the index finger, with room between the two tips.
            let index = &hand.fingers[0];
            assert!(tip.z > held.z + 0.015);
            assert!(hand.finger(index, tip) > radius);
            assert!(index.line.last().unwrap().0.y < tip.y - 0.02);
        }
    }

    #[test]
    fn a_closed_hand_is_of_human_size_and_leaves_room_for_the_grip() {
        let skeleton = Skeleton::new(0.9);
        let bind = skeleton.bind[Bone::HandL.idx()];
        let (wrist, turn) = (bind.p.as_vec3(), dquat_to_quat(bind.q).inverse());
        for detail in Detail::ALL {
            for (mitten, over) in [(false, true), (false, false), (true, true)] {
                let hands = Hands {
                    skeleton: &skeleton,
                    size: 1.,
                    detail,
                };
                let cut = Cut {
                    cuff: 0.09,
                    over,
                    mitten,
                    guard: true,
                };
                let piece = hands.gloves(&cut, |_| 0.05, false);
                let back = |c: &Corner| (turn * (c.p - wrist), turn * c.n);
                let points: Vec<_> = piece.corners.iter().map(back).collect();
                let fist = points.iter().filter(|(p, _)| p.x > -0.07 && p.y < -0.04);
                let (mut low, mut high) = (Vec3::MAX, Vec3::MIN);
                for &(p, _) in fist {
                    (low, high) = (low.min(p), high.max(p));
                    // Nothing pokes into the grip.
                    let r = (p.truncate() - SHAFT).length();
                    assert!(r > GRIP - 0.004, "{detail:?}: {p} is {r} from the shaft");
                }
                let size = high - low;
                assert!((0.085..0.125).contains(&size.z), "{detail:?}: {size}");
                assert!((0.06..0.11).contains(&size.x), "{detail:?}: {size}");
                // Faces look the way their normals do.
                let wrong = (piece.tris.iter())
                    .filter(|f| f.iter().all(|&i| points[i as usize].0.x > -0.07))
                    .filter(|f| {
                        let [a, b, c] = f.map(|i| points[i as usize]);
                        (b.0 - a.0).cross(c.0 - a.0).dot(a.1 + b.1 + c.1) < 0.
                    })
                    .count();
                assert!(wrong * 50 < piece.tris.len(), "{detail:?}: {wrong} turned");
            }
        }
    }
}
