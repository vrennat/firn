//! The body under the clothes, and which bones move which part of it.
//!
//! Everything is cut for a skier of 1.80 m in the pose of the skeleton and
//! brought to size at the end. Measures are the means of the ANSUR II survey
//! (US Army 2012, 4082 men and 1986 women), scaled to that height. Men:
//! chest 1.059 m round, waist 0.941, seat 1.019, thigh 0.625, calf 0.392, upper
//! arm 0.358, forearm 0.310, neck 0.398, shoulders 0.510 across; head 0.199
//! long, 0.154 wide, chin to root of the nose 0.122; hand 0.193. Women: 0.947,
//! 0.861, 1.021, 0.616, 0.372, 0.306, 0.293, 0.330, 0.450; 0.187, 0.148, 0.111;
//! 0.181. The survey's waist is at the navel; skiers are taken a little
//! leaner. A head is 0.24 m high, so that 1.80 m is 7.5 heads.

use super::field::{bump, curve, mix, step};
use super::traits::Traits;
use crate::character::look::{Body, Look, Sculpt};
use crate::character::skeleton::{Bone, Skeleton};
use glam::Vec3;

/// Left first, as in the skeleton.
pub const SIDES: [f32; 2] = [1., -1.];

/// Up to four bones that share a place, and how much each of them pulls.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hold {
    bone: [u8; 4],
    share: [f32; 4],
}

impl Hold {
    pub const fn one(bone: Bone) -> Self {
        Self {
            bone: [bone as u8, 0, 0, 0],
            share: [1., 0., 0., 0.],
        }
    }

    pub fn of(pull: &[(Bone, f32)]) -> Self {
        let pull = pull.iter().map(|(b, s)| (*b as u8, *s));
        Self::strongest(pull)
    }

    /// The same for places in the mesh by their number, as those of the hair.
    pub fn places(pull: impl Iterator<Item = (usize, f32)>) -> Self {
        Self::strongest(pull.map(|(b, s)| (b as u8, s)))
    }

    fn strongest(pull: impl Iterator<Item = (u8, f32)>) -> Self {
        let mut all = [(0u8, 0f32); 16];
        let mut n = 0;
        for (bone, share) in pull.filter(|p| p.1 > 1e-4) {
            if let Some(same) = all[..n].iter_mut().find(|a| a.0 == bone) {
                same.1 += share;
            } else if n < all.len() {
                all[n] = (bone, share);
                n += 1;
            }
        }
        all[..n].sort_by(|a, b| b.1.total_cmp(&a.1));
        let sum: f32 = all[..4].iter().map(|a| a.1).sum::<f32>().max(1e-6);
        Self {
            bone: std::array::from_fn(|i| all[i].0),
            share: std::array::from_fn(|i| all[i].1 / sum),
        }
    }

    pub fn mix(self, other: Self, t: f32) -> Self {
        if t <= 0. {
            return self;
        }
        let part = |h: Self, by: f32| (0..4).map(move |i| (h.bone[i], h.share[i] * by));
        Self::strongest(part(self, 1. - t).chain(part(other, t)))
    }

    /// The bones, by their place in the skeleton, and their shares.
    pub fn shares(&self) -> impl Iterator<Item = (usize, f32)> {
        let all = self.bone.into_iter().zip(self.share);
        all.filter(|s| s.1 > 0.).map(|(b, s)| (usize::from(b), s))
    }

    /// Bones and shares out of 255, which sum to exactly 255.
    pub fn packed(&self) -> ([u8; 4], [u8; 4]) {
        let mut share = self.share.map(|s| (s * 255.).round() as i32);
        share[0] += 255 - share.iter().sum::<i32>();
        (self.bone, share.map(|s| s.clamp(0, 255) as u8))
    }
}

/// A level cut through the trunk: middle fore and aft, half widths, and how
/// full the corners are (2 is an ellipse).
#[derive(Clone, Copy, Debug)]
pub struct Slice {
    pub side: f32,
    pub front: f32,
    pub back: f32,
    pub full: f32,
}

impl Slice {
    pub fn radius(&self, angle: f32) -> f32 {
        let (s, c) = angle.sin_cos();
        let deep = if c >= 0. { self.front } else { self.back };
        let sum = (s / self.side).abs().powf(self.full) + (c / deep).abs().powf(self.full);
        sum.powf(-1. / self.full)
    }

    pub fn grown(mut self, by: f32) -> Self {
        self.side += by;
        self.front += by;
        self.back += by;
        self
    }
}

/// Heads and hands vary less with height than the long bones do.
pub(in crate::character) fn head_and_hand_scale(scale: f32) -> f32 {
    mix(1., scale, 0.45)
}

/// Measures of one skier at the size of 1.80 m.
#[derive(Clone)]
pub struct Form {
    /// From -1, slight, to 1, heavy.
    pub girth: f32,
    /// From 0, a man's frame, to 1, a woman's.
    pub woman: f32,
    /// Against the simulated skier, and for the head, hands and what they wear.
    pub scale: f32,
    pub small: f32,
    /// The original face the scalp and hair are fitted to.
    features: usize,
    pub face: Traits,
    pub sculpt: Sculpt,
    pub limb: f32,
    pub shoulder: [Vec3; 2],
    pub elbow: [Vec3; 2],
    pub wrist: [Vec3; 2],
    pub hip: [Vec3; 2],
    pub ankle: [Vec3; 2],
}

fn face_mix(body: Body) -> f32 {
    step(0.1, -0.45, body.frame())
}

/// Where to put the inherited balance, age and freckles on the editor rails.
/// Use the same complexion and base face as the preview without fitting a rig.
pub(crate) fn face_defaults(look: &Look) -> (f32, f32, f32) {
    let mix = face_mix(look.body);
    let t = Traits::sculpted(look.features(), mix, look.body.girth(), look.sculpt);
    (mix, t.age, t.freckles)
}

impl Form {
    /// With the first face.
    pub fn new(body: Body) -> Self {
        let mut plain = body;
        plain.set_place(0, Body::default().places()[0]);
        let bones = Skeleton::fitted([-0.88, 0.88], plain);
        let at = |pair: [Bone; 2]| pair.map(|b| bones.bind[b.idx()].p.as_vec3());
        let scale = body.scale();
        let woman = face_mix(body);
        Self {
            girth: body.girth(),
            woman,
            features: 0,
            face: Traits::new(0, woman, body.girth()),
            sculpt: Sculpt::default(),
            scale,
            small: head_and_hand_scale(scale),
            limb: 1. + 0.17 * body.girth(),
            shoulder: at([Bone::UpperArmL, Bone::UpperArmR]),
            elbow: at([Bone::ForearmL, Bone::ForearmR]),
            wrist: at([Bone::HandL, Bone::HandR]),
            hip: at([Bone::ThighL, Bone::ThighR]),
            ankle: at([Bone::BootL, Bone::BootR]),
        }
    }

    pub fn of(body: Body, face: usize, sculpt: Sculpt) -> Self {
        let mut form = Self::new(body);
        form.features = face;
        form.face = Traits::sculpted(face, form.woman, form.girth, sculpt);
        form.sculpt = sculpt;
        form
    }

    pub fn skull(&self) -> Traits {
        Traits::new(self.features, self.woman, self.girth)
    }

    /// In front of an ear the hair lies close to the temple, and the chin
    /// strap starts at the pad. Taper face edits into that fixed surface.
    pub fn face_point(&self) -> impl Fn(Vec3) -> Vec3 + '_ {
        let skull = self.skull();
        let reach = self.sculpt.extension(0).abs().min(1.);
        move |p| {
            let mut temple = step(53., 69., p.x) * step(66., 43., p.z);
            if reach > 0. {
                // Carry the jaw around its corner under the ear. Otherwise
                // its widest point forms a spike ahead of the cheek.
                let taper = step(17., 48., p.y).max(step(65., 74., p.x));
                temple *= (1. - reach) + reach * taper;
            }
            let q = self.face.moved(p);
            if temple > 0. && self.sculpt != Sculpt::default() {
                q.lerp(skull.moved(p), temple)
            } else {
                q
            }
        }
    }

    /// The trunk at a height: pelvis and glutes, waist, rib cage, shoulders.
    pub fn trunk(&self, y: f32) -> Slice {
        let w = self.woman;
        let line = |points: &[(f32, f32)]| curve(points, y);
        let side = line(&[
            (0.84, 0.168),
            (0.93, mix(0.176, 0.186, w)),
            (1.02, mix(0.167, 0.174, w)),
            (1.13, mix(0.155, 0.139, w)),
            (1.24, mix(0.160, 0.143, w)),
            (1.36, mix(0.187, 0.164, w)),
            (1.44, mix(0.190, 0.168, w)),
            (1.50, mix(0.150, 0.132, w)),
            (1.56, 0.070),
        ]);
        let front = line(&[
            (0.84, 0.088),
            (0.95, 0.098),
            (1.05, 0.100),
            (1.14, mix(0.103, 0.088, w)),
            (1.24, mix(0.110, 0.098, w)),
            (1.34, mix(0.126, 0.140, w)),
            (1.41, mix(0.118, 0.112, w)),
            (1.48, 0.088),
            (1.56, 0.060),
        ]);
        let back = line(&[
            (0.84, 0.105),
            (0.93, mix(0.142, 0.150, w)),
            (1.03, 0.118),
            (1.13, 0.090),
            (1.24, 0.102),
            (1.38, mix(0.120, 0.106, w)),
            (1.46, 0.108),
            (1.52, 0.090),
            (1.56, 0.070),
        ]);
        let wide = 1. + 0.12 * self.girth;
        // Weight goes to the belly first.
        let belly = 1. + 0.30 * self.girth.max(0.) * bump((y - 1.10) / 0.24);
        Slice {
            side: side * wide * mix(1., belly, 0.6),
            front: front * wide * belly,
            back: back * wide,
            full: 2.25,
        }
    }

    /// Bones that move the trunk at `p` and what is worn there.
    pub fn trunk_hold(&self, p: Vec3) -> Hold {
        let levels = [
            (Bone::Pelvis, 1.075),
            (Bone::Spine1, 1.175),
            (Bone::Spine2, 1.305),
            (Bone::Spine3, 1.440),
            (Bone::Neck, 1.575),
        ];
        let up = |i: usize| match levels.get(i) {
            _ if i == 0 => 1.,
            Some((_, y)) => step(y - 0.062, y + 0.062, p.y),
            None => 0.,
        };
        // The shoulder goes along when an arm is lifted.
        let shoulder = step(0.05, 0.17, p.x.abs()) * step(1.36, 1.50, p.y) * 0.6;
        let collar = [Bone::ClavicleL, Bone::ClavicleR][usize::from(p.x < 0.)];
        let mut pull = [(collar, shoulder); 6];
        for (i, (bone, _)) in levels.iter().enumerate() {
            pull[i] = (*bone, up(i) * (1. - up(i + 1)) * (1. - shoulder));
        }
        pull[5] = (collar, shoulder);
        Hold::of(&pull)
    }

    /// Bones that move the coat from the waist down and what lies under it.
    /// In front it lies on the thighs, behind it hangs from the seat.
    pub fn skirt_hold(&self, p: Vec3) -> Hold {
        let front = step(-0.11, 0.06, p.z + 0.03);
        // The further out a place lies, the longer the way over which it has to
        // bend, or the cloth would turn over itself in the crease of the hip.
        let down = step(mix(1.06, 1.17, front), mix(0.88, 0.83, front), p.y);
        // Behind it hangs from the seat, half of which goes with the thighs.
        let thigh = down * mix(0.50, 0.78, front);
        let left = step(-0.075, 0.075, p.x);
        let own = Hold::of(&[
            (Bone::Pelvis, 1. - thigh),
            (Bone::ThighL, thigh * left),
            (Bone::ThighR, thigh * (1. - left)),
        ]);
        self.trunk_hold(p).mix(own, step(1.18, 1.06, p.y))
    }

    /// Bones that move an arm and its sleeve. The armpit stays with the ribs.
    pub fn arm_hold(&self, p: Vec3, side: usize) -> Hold {
        let bones = [
            [Bone::UpperArmL, Bone::ForearmL, Bone::HandL],
            [Bone::UpperArmR, Bone::ForearmR, Bone::HandR],
        ][side];
        let from = self.shoulder[side];
        let line = self.wrist[side] - from;
        let long = line.length();
        let way = line / long;
        let q = p - from;
        let along = q.dot(way);
        let top = Vec3::new(-way.y * SIDES[side], way.x.abs(), 0.);
        let under = (-q.dot(top) / 0.10).clamp(0., 1.);
        let near = step(0.17, 0.10, (q - way * along).length());
        let root = step(mix(-0.075, 0.015, under), mix(0.085, 0.165, under), along) * near;
        // Over a longer way in the crook, as behind the knee.
        let crook = 0.045 * step(-0.02, 0.05, (q - way * along).z);
        let elbow = step(0.235 - crook, 0.385 + crook, along);
        let wrist = step(long - 0.035, long + 0.02, along);
        let arm = Hold::of(&[
            (bones[0], 1. - elbow),
            (bones[1], elbow * (1. - wrist)),
            (bones[2], elbow * wrist),
        ]);
        self.trunk_hold(p).mix(arm, root)
    }

    /// Bones that move a leg and its trouser. Under the coat it moves as the
    /// coat does, so that neither comes through the other.
    pub fn leg_hold(&self, p: Vec3) -> Hold {
        // Cloth goes from one leg to the other at the crotch, and less so below it.
        let both = mix(0.010, 0.050, step(0.69, 0.79, p.y));
        let left = step(-both, both, p.x);
        let front = step(-0.10, 0.08, p.z + 0.03);
        // Behind, the seat is drawn out over a long way when the hip bends. A short one
        // would leave a ledge of cloth hanging over the thighs.
        let thigh = step(mix(1.05, 1.09, front), mix(0.75, 0.92, front), p.y);
        // Cloth turns over itself where it lies further inside of a bend than the way over
        // which it bends is long: behind the knee it takes twice that of the front.
        let inside = 0.070 * step(0.02, -0.09, p.z);
        let knee = step(0.665 + inside, 0.515 - inside, p.y);
        let foot = 1. - self.shin(p.y);
        let mut pull = [(Bone::Pelvis, 1. - thigh); 7];
        for (i, (share, [a, b, c])) in [
            (left, [Bone::ThighL, Bone::ShankL, Bone::BootL]),
            (1. - left, [Bone::ThighR, Bone::ShankR, Bone::BootR]),
        ]
        .into_iter()
        .enumerate()
        {
            pull[i * 3 + 1] = (a, share * thigh * (1. - knee));
            pull[i * 3 + 2] = (b, share * thigh * knee * (1. - foot));
            pull[i * 3 + 3] = (c, share * thigh * knee * foot);
        }
        // Cloth sags between two lifted thighs, and the fork with it: left to the thighs
        // alone it pokes out between them.
        let lap = 0.55 * step(0.085, 0.01, p.x.abs()) * step(0.69, 0.79, p.y) * front;
        let own = Hold::of(&pull).mix(Hold::one(Bone::Pelvis), lap);
        let behind = step(-0.03, -0.12, p.z + 0.03);
        let coat = step(mix(0.79, 0.93, behind), mix(0.895, 1.02, behind), p.y);
        own.mix(self.skirt_hold(p), coat)
    }

    /// Share of the shin in what moves the cuff of a boot and the cloth over
    /// it. The rest belongs to the foot.
    pub fn shin(&self, y: f32) -> f32 {
        step(0.15, 0.29, y)
    }

    /// From the 1.80 m skier to this one. The boots keep their place and size.
    pub fn sized(&self, p: Vec3) -> Vec3 {
        const ANKLE: f32 = 0.14;
        let mut q = Vec3::new(p.x, p.y - ANKLE, p.z) * self.scale + Vec3::Y * ANKLE;
        let low = step(0.62, 0.36, p.y);
        if low > 0. && p.x != 0. {
            let foot = self.ankle[usize::from(p.x < 0.)];
            let own = foot + (p - foot) * Vec3::new(1., self.scale, 1.);
            q.x = mix(q.x, own.x, low);
            q.z = mix(q.z, own.z, low);
        }
        q
    }

    /// A height on the 1.80 m skier as a height on this one.
    pub fn up(&self, y: f32) -> f32 {
        self.sized(Vec3::Y * y).y
    }

    /// The same for what sits on the head, which varies less than height. A
    /// woman's is a little smaller than that of a man of her height.
    pub fn sized_head(&self, p: Vec3) -> Vec3 {
        const NAPE: Vec3 = Vec3::new(0., 1.60, -0.005);
        self.sized(NAPE) + (p - NAPE) * (self.small * (1. - 0.035 * self.woman))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Everything is cut for one height and brought to size once.
    #[test]
    fn clothes_are_cut_on_the_same_bones_for_every_height() {
        let plain = Form::new(Body::default());
        for place in Body::ENDS[0]..=Body::ENDS[1] {
            let mut body = Body::default();
            body.set_place(0, place);
            let form = Form::new(body);
            assert_eq!(form.wrist, plain.wrist, "{place}");
            assert_eq!(form.shoulder, plain.shoulder, "{place}");
            assert_eq!(form.hip, plain.hip, "{place}");
        }
    }
}
