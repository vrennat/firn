//! The body under the clothes: how wide it is where, and which bones move
//! which part of it. Clothes are cut from these numbers plus some room, and
//! hang from the same field of weights, so cloth and body move together.

use super::cloth::{Hold, curve, mix, step};
use crate::character::look::Body;
use crate::character::skeleton::{Bone, Skeleton};
use glam::Vec3;

/// A level cut through the trunk or a piece of clothing around it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slice {
    pub y: f32,
    /// Middle, fore and aft.
    pub z: f32,
    /// Half widths: to the side, to the front and to the back.
    pub side: f32,
    pub front: f32,
    pub back: f32,
    /// 1 is an ellipse. Smaller has fuller corners.
    pub square: f32,
}

impl Slice {
    /// The edge at an angle, 0 in front and a quarter turn on the left.
    pub fn at(&self, angle: f32) -> Vec3 {
        let bend = |v: f32| v.signum() * v.abs().powf(self.square);
        let (s, c) = angle.sin_cos();
        let deep = if c >= 0. { self.front } else { self.back };
        Vec3::new(bend(s) * self.side, self.y, self.z + bend(c) * deep)
    }

    /// Direction out of the edge, level.
    pub fn out(&self, angle: f32) -> Vec3 {
        let ahead = self.at(angle + 0.05) - self.at(angle - 0.05);
        Vec3::new(-ahead.z, 0., ahead.x).normalize_or(Vec3::Z)
    }

    pub fn grown(mut self, by: f32) -> Self {
        self.side += by;
        self.front += by;
        self.back += by;
        self
    }
}

/// A trunk or a coat from bottom to top.
#[derive(Clone, Debug, PartialEq)]
pub struct Trunk(pub Vec<Slice>);

impl Trunk {
    pub fn at(&self, y: f32) -> Slice {
        let line = |f: fn(&Slice) -> f32| {
            // Few enough points for the stack.
            let mut points = [(0., 0.); 16];
            let n = self.0.len().min(16);
            for (to, s) in points.iter_mut().zip(&self.0) {
                *to = (s.y, f(s));
            }
            curve(&points[..n], y)
        };
        Slice {
            y,
            z: line(|s| s.z),
            side: line(|s| s.side),
            front: line(|s| s.front),
            back: line(|s| s.back),
            square: line(|s| s.square),
        }
    }

    pub fn point(&self, y: f32, angle: f32, lift: f32) -> Vec3 {
        let slice = self.at(y);
        slice.at(angle) + slice.out(angle) * lift
    }

    /// `p`, or the nearest place level with it that is `gap` outside.
    pub fn outside(&self, p: Vec3, gap: f32) -> Vec3 {
        let slice = self.at(p.y).grown(gap);
        let (x, z) = (p.x, p.z - slice.z);
        let deep = if z > 0. { slice.front } else { slice.back };
        let power = 2. / slice.square;
        let reach = (x / slice.side).abs().powf(power) + (z / deep).abs().powf(power);
        if reach >= 1. || reach < 1e-6 {
            return p;
        }
        let grow = reach.powf(-1. / power);
        Vec3::new(x * grow, p.y, slice.z + z * grow)
    }

    /// The angle at which a level line in direction `x` over `z` meets the edge.
    pub fn angle(&self, y: f32, x: f32, front: bool) -> f32 {
        let slice = self.at(y);
        let t = (x / slice.side).clamp(-1., 1.);
        let a = t.signum() * t.abs().powf(1. / slice.square).asin();
        if front { a } else { std::f32::consts::PI - a }
    }
}

/// Measures of one skier.
#[derive(Clone, Debug)]
pub struct Figure {
    /// Size against the 1.80 m skier.
    pub scale: f32,
    /// Size of head, hands and gear, which vary less than height.
    pub small: f32,
    /// Thickness of limbs against the medium build.
    pub limb: f32,
    pub trunk: Trunk,
    /// Hip joint, knee and ankle of each leg.
    pub leg: [[Vec3; 3]; 2],
    /// Shoulder joint, elbow and wrist of each arm.
    pub arm: [[Vec3; 3]; 2],
    pub head: Vec3,
    pub chest: Vec3,
    pub waist: Vec3,
}

/// Left first, as in the skeleton.
pub const SIDES: [f32; 2] = [1., -1.];

impl Figure {
    pub fn new(skeleton: &Skeleton, body: Body) -> Self {
        let at = |b: Bone| skeleton.bind[b.idx()].p.as_vec3();
        let scale = skeleton.scale as f32;
        let girth = body.girth();
        let frame = body.frame();
        // Weight goes to the belly first, muscle and bone everywhere.
        let wide = scale * (1. + 0.14 * girth);
        let belly = scale * (1. + if girth > 0. { 0.28 } else { 0.18 } * girth);
        let hips = 1. - 0.09 * frame;
        let shoulders = 1. + 0.065 * frame;
        let bust = (-frame).max(0.) * 0.016 * scale;
        let up = |y: f32| 0.14 + (y - 0.14) * scale;
        #[rustfmt::skip]
        let rows = [
            // y      z       side                       front                     back           square
            (0.925, -0.030, 0.178 * wide * hips,       0.092 * wide,            0.110 * wide,  0.94),
            (1.010, -0.030, 0.170 * wide * hips,       0.098 * belly,           0.128 * wide,  0.92),
            (1.090, -0.028, 0.158 * wide * hips,       0.102 * belly,           0.112 * wide,  0.92),
            (1.190, -0.020, 0.138 * belly,             0.098 * belly,           0.092 * wide,  0.92),
            (1.290, -0.016, 0.148 * wide,              0.108 * wide,            0.104 * wide,  0.90),
            (1.385, -0.013, 0.160 * wide * shoulders,  0.120 * wide + bust,     0.112 * wide,  0.89),
            (1.456, -0.013, 0.164 * wide * shoulders,  0.100 * wide,            0.105 * wide,  0.90),
            (1.535, -0.013, 0.148 * scale * shoulders, 0.075 * wide,            0.088 * wide,  0.93),
            (1.570, -0.010, 0.092 * scale,             0.064 * wide,            0.075 * wide,  1.0),
            (1.600, -0.004, 0.066 * wide,              0.060 * wide,            0.066 * wide,  1.0),
            (1.660,  0.004, 0.060 * wide,              0.058 * wide,            0.062 * wide,  1.0),
        ];
        let trunk = Trunk(
            rows.iter()
                .map(|&(y, z, side, front, back, square)| Slice {
                    y: up(y),
                    z: z * scale,
                    side,
                    front,
                    back,
                    square,
                })
                .collect(),
        );
        Self {
            scale,
            small: mix(1., scale, 0.45),
            limb: scale * (1. + 0.2 * girth),
            trunk,
            leg: [
                [Bone::ThighL, Bone::ShankL, Bone::BootL].map(at),
                [Bone::ThighR, Bone::ShankR, Bone::BootR].map(at),
            ],
            arm: [
                [Bone::UpperArmL, Bone::ForearmL, Bone::HandL].map(at),
                [Bone::UpperArmR, Bone::ForearmR, Bone::HandR].map(at),
            ],
            head: at(Bone::Head),
            chest: at(Bone::Spine3),
            waist: at(Bone::Spine1),
        }
    }

    /// Height in the body of the 1.80 m skier, for cutting clothes by numbers
    /// that do not depend on who wears them.
    pub fn up(&self, y: f32) -> f32 {
        0.14 + (y - 0.14) * self.scale
    }

    /// The other way round.
    pub fn down(&self, y: f32) -> f32 {
        0.14 + (y - 0.14) / self.scale
    }

    /// Half thickness of the leg, front to back and side to side, `t` from 0
    /// at the hip over 1 at the knee to 2 at the ankle.
    pub fn leg_girth(&self, t: f32) -> f32 {
        self.limb
            * curve(
                &[
                    (0., 0.090),
                    (0.3, 0.086),
                    (0.7, 0.068),
                    (1., 0.058),
                    (1.3, 0.058),
                    (1.6, 0.046),
                    (2., 0.036),
                ],
                t,
            )
    }

    /// Half thickness of the arm, `t` from 0 at the shoulder over 1 at the
    /// elbow to 2 at the wrist.
    pub fn arm_girth(&self, t: f32) -> f32 {
        self.limb
            * curve(
                &[
                    (0., 0.058),
                    (0.35, 0.052),
                    (0.8, 0.043),
                    (1., 0.042),
                    (1.3, 0.043),
                    (1.7, 0.033),
                    (2., 0.028),
                ],
                t,
            )
    }

    /// Bones that move the trunk and what hangs around it at `p`. Below the
    /// waist the cloth follows the thighs, in front more than behind.
    pub fn trunk_hold(&self, p: Vec3) -> Hold {
        let y = self.down(p.y);
        let x = p.x / self.scale;
        if y > 1.13 {
            let mut shares = [0.; 5];
            let levels = [1.11, 1.19, 1.31, 1.44, 1.575];
            for (i, share) in shares.iter_mut().enumerate() {
                let below = if i == 0 {
                    1.
                } else {
                    step(levels[i - 1], levels[i], y)
                };
                let above = if i == 4 {
                    0.
                } else {
                    step(levels[i], levels[i + 1], y)
                };
                *share = below * (1. - above);
            }
            // The shoulder goes along when an arm is lifted.
            let shoulder = step(0.05, 0.17, x.abs()) * step(1.40, 1.50, y) * 0.55;
            let collar = if x > 0. {
                Bone::ClavicleL
            } else {
                Bone::ClavicleR
            };
            let rest = 1. - shoulder;
            return Hold::of(&[
                (Bone::Pelvis, shares[0] * rest),
                (Bone::Spine1, shares[1] * rest),
                (Bone::Spine2, shares[2] * rest),
                (Bone::Spine3, shares[3] * rest),
                (Bone::Neck, shares[4] * rest),
                (collar, shoulder),
            ]);
        }
        let left = step(-0.075, 0.075, x);
        let thigh = self.thigh(p);
        Hold::of(&[
            (Bone::Pelvis, 1. - thigh),
            (Bone::ThighL, thigh * left),
            (Bone::ThighR, thigh * (1. - left)),
        ])
    }

    /// The same for the skirt of a jacket. Behind it hangs from the hips and
    /// does not follow the legs under the seat.
    pub fn coat_hold(&self, p: Vec3) -> Hold {
        let front = step(-0.095, 0.045, p.z / self.scale + 0.03);
        self.trunk_hold(p).mix(Hold::one(Bone::Pelvis), {
            let skirt = step(1.13, 1.05, self.down(p.y));
            skirt * (1. - front) * 0.85
        })
    }

    /// Share of the thigh in the hold around the hips. Reaches further up in
    /// front, where cloth lies on the lifted leg, than behind.
    fn thigh(&self, p: Vec3) -> f32 {
        let hip = self.down(self.leg[0][0].y);
        let y = self.down(p.y);
        let front = step(-0.10, 0.08, p.z / self.scale + 0.03);
        let top = mix(0.03, 0.075, front);
        let bottom = mix(-0.17, -0.105, front);
        step(hip + top, hip + bottom, y)
    }

    /// Bones that move a trouser leg, side 0 on the left.
    pub fn leg_hold(&self, p: Vec3, side: usize) -> Hold {
        let bones = [
            [Bone::ThighL, Bone::ShankL, Bone::BootL],
            [Bone::ThighR, Bone::ShankR, Bone::BootR],
        ];
        let [thigh, shank, boot] = bones[side];
        let [hip, knee, _] = self.leg[side];
        let s = self.scale;
        if p.y > hip.y - 0.2 * s {
            // Joins the field of the trunk.
            let around = self.trunk_hold(p);
            let inner = step(0.075 * s, 0.03 * s, p.x.abs());
            let own = Hold::of(&[(Bone::Pelvis, 1. - self.thigh(p)), (thigh, self.thigh(p))]);
            // Under a jacket it moves as the jacket does.
            let covered = step(0.885, 0.945, self.down(p.y));
            return own.mix(around, inner).mix(self.coat_hold(p), covered);
        }
        let bend = step(knee.y + 0.075 * s, knee.y - 0.075 * s, p.y);
        let foot = 1. - self.shin(p.y);
        Hold::of(&[
            (thigh, 1. - bend),
            (shank, bend * (1. - foot)),
            (boot, bend * foot),
        ])
    }

    /// Share of the shin in what moves the cuff of a boot and the cloth over
    /// it. The rest belongs to the foot.
    fn shin(&self, y: f32) -> f32 {
        let ankle = self.leg[0][2].y;
        step(ankle + 0.01, ankle + 0.15, y)
    }

    /// Bones that move the cuff of a boot.
    pub fn cuff_hold(&self, p: Vec3, side: usize) -> Hold {
        let (shank, boot) = [(Bone::ShankL, Bone::BootL), (Bone::ShankR, Bone::BootR)][side];
        let shin = self.shin(p.y);
        Hold::of(&[(shank, shin), (boot, 1. - shin)])
    }

    /// Bones that move a sleeve at `t` as in [`Self::arm_girth`].
    pub fn arm_hold(&self, t: f32, side: usize) -> Hold {
        let bones = [
            [
                Bone::ClavicleL,
                Bone::UpperArmL,
                Bone::ForearmL,
                Bone::HandL,
            ],
            [
                Bone::ClavicleR,
                Bone::UpperArmR,
                Bone::ForearmR,
                Bone::HandR,
            ],
        ];
        let [collar, upper, fore, hand] = bones[side];
        let root = step(-0.26, 0.24, t);
        let elbow = step(0.8, 1.2, t);
        let wrist = step(1.9, 2.1, t) * 0.8;
        Hold::of(&[
            (Bone::Spine3, (1. - root) * 0.45),
            (collar, (1. - root) * 0.55),
            (upper, root * (1. - elbow)),
            (fore, root * elbow * (1. - wrist)),
            (hand, root * elbow * wrist),
        ])
    }

    /// The point of an arm at `t` (0 shoulder, 1 elbow, 2 wrist, beyond: on).
    pub fn along_arm(&self, side: usize, t: f32) -> Vec3 {
        let [a, b, c] = self.arm[side];
        if t < 1. {
            a + (b - a) * t
        } else {
            b + (c - b) * (t - 1.)
        }
    }

    /// The point of a leg at `t` (0 hip, 1 knee, 2 ankle).
    pub fn along_leg(&self, side: usize, t: f32) -> Vec3 {
        let [a, b, c] = self.leg[side];
        if t < 1. {
            a + (b - a) * t
        } else {
            b + (c - b) * (t - 1.)
        }
    }

    /// Points on the bare skin, to test clothes.
    #[cfg(test)]
    pub fn skin(&self) -> Vec<Bare> {
        use std::f32::consts::TAU;
        let mut out = vec![];
        for i in 0..24 {
            let y = self.up(mix(0.94, 1.56, i as f32 / 23.));
            for k in 0..24 {
                let a = k as f32 / 24. * TAU;
                let slice = self.trunk.at(y);
                let p = slice.at(a);
                out.push(Bare {
                    p,
                    out: slice.out(a),
                    hold: self.trunk_hold(p),
                    part: Limb::Trunk,
                });
            }
        }
        for side in 0..2 {
            for (i, k) in (0..40 * 12).map(|j| (j / 12, j % 12)) {
                let (s, co) = (k as f32 / 12. * TAU).sin_cos();
                let t = (i as f32 / 39. * 1.9).max(0.28);
                let way = Vec3::new(s, 0., co);
                let p = self.along_leg(side, t) + way * self.leg_girth(t);
                out.push(Bare {
                    p,
                    out: way,
                    hold: self.leg_hold(p, side),
                    part: Limb::Leg,
                });
                let t = mix(0.15, 1.9, i as f32 / 39.);
                let c = self.along_arm(side, t);
                let ahead = (self.along_arm(side, t + 0.05) - c).normalize();
                let up = ahead.cross(Vec3::Z).normalize();
                let way = Vec3::Z * s + up * co;
                out.push(Bare {
                    p: c + way * self.arm_girth(t),
                    out: way,
                    hold: self.arm_hold(t, side),
                    part: Limb::Arm,
                });
            }
        }
        out
    }
}

/// A point of the skin, the way out of the body there and what moves it.
#[cfg(test)]
pub struct Bare {
    pub p: Vec3,
    pub out: Vec3,
    pub hold: Hold,
    pub part: Limb,
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limb {
    Trunk,
    Leg,
    Arm,
}
