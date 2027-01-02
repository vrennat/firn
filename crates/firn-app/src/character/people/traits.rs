//! What makes a face somebody's own: a few numbers that move the points of the middle
//! face in `head.rs`. Each of the four starting faces can be shaped further.

use super::field::{bump, curve, mix, step};
use crate::character::look::Sculpt;
use glam::{Vec2, Vec3};

/// Differences from the middle face, in mm where nothing else is said.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Traits {
    /// Share by which the jaw is wider at its corners, and the chin.
    pub jaw: f32,
    pub chin: f32,
    /// Extra width at the sides and under the mouth, independent of the lips.
    jaw_width: f32,
    /// Share by which the chin is wider by hand, out to the sides of the jaw.
    chin_width: f32,
    /// How much farther down and ahead the chin is.
    pub chin_at: [f32; 2],
    /// Extra reach of the whole chin, including its underside.
    projection: f32,
    /// Share by which all below the eyes is longer.
    pub long: f32,
    /// How much farther down the whole chin is. The face between it and the eyes takes
    /// the stretch, so the chin stays as round as it was.
    drop: f32,
    /// How sharp the edge of the jaw is from the ear to the chin.
    pub edge: f32,
    /// Fullness of the cheeks, and how far the cheekbones stand out.
    pub cheek: f32,
    pub bone: f32,
    /// Carry a pronounced cheekbone farther into the cheek.
    broad_arch: f32,
    /// Ridge over the eyes.
    pub ridge: f32,
    /// Nose: share by which it is wider, longer by, higher bridge by, tip up by, and share
    /// by which it stands out less.
    pub nose: [f32; 5],
    /// How much longer the nose, how much higher its tip and how much farther out all of
    /// it is made by hand. It shifts the lip and the bridge with it, where a preset only
    /// moves the nose.
    reach: [f32; 3],
    /// Shares by which the lips are fuller and the mouth is wider.
    pub lips: f32,
    pub mouth: f32,
    /// At the stops the skin around the corners has to move too.
    stretch: f32,
    pout: f32,
    /// Eyes: how far the upper lid is raised, how much higher the outer corner is,
    /// farther apart by, and how much of a fold hides the upper lid, 0 to 1.
    pub eyes: [f32; 4],
    /// Vertical scale of the socket and the eye inside it.
    pub eye_height: f32,
    /// Longer lashes, 0 to 1.
    pub lashes: f32,
    /// Brows: how thick, how much higher, and how much higher their arch.
    pub brows: [f32; 3],
    /// Lines of age, 0 to 1.
    pub age: f32,
    /// Freckles, 0 to 1.
    pub freckles: f32,
    /// Share by which the neck is thinner.
    pub neck: f32,
}

const MIDDLE: Traits = Traits {
    jaw: 0.,
    chin: 0.,
    jaw_width: 0.,
    chin_width: 0.,
    chin_at: [0.; 2],
    projection: 0.,
    long: 0.,
    drop: 0.,
    edge: 1.2,
    cheek: 0.,
    bone: 0.,
    broad_arch: 0.,
    ridge: 0.,
    nose: [0.; 5],
    reach: [0.; 3],
    lips: 0.,
    mouth: 0.,
    stretch: 0.,
    pout: 0.,
    eyes: [0.; 4],
    eye_height: 1.,
    lashes: 0.2,
    brows: [4.4, 0., 0.],
    age: 0.,
    freckles: 0.,
    neck: 0.,
};

/// Man and woman of each face.
const FACES: [[Traits; 2]; super::super::look::FACES.len()] = [
    // Even and open.
    [
        MIDDLE,
        Traits {
            jaw: -0.10,
            chin: -0.17,
            chin_at: [-4.5, -2.0],
            long: -0.045,
            edge: 0.6,
            cheek: 1.8,
            bone: 1.0,
            ridge: -5.0,
            nose: [-0.17, -1.8, -3.0, 2.2, 0.20],
            lips: 0.42,
            mouth: -0.05,
            eyes: [1.0, 0.9, 0., 0.],
            lashes: 1.,
            brows: [2.7, 2.0, 1.2],
            freckles: 0.7,
            neck: 0.15,
            ..MIDDLE
        },
    ],
    // Broad and strong.
    [
        Traits {
            jaw: 0.145,
            chin: 0.24,
            chin_at: [1.5, 2.],
            edge: 2.4,
            cheek: 1.4,
            bone: 1.2,
            ridge: 1.6,
            nose: [0.30, 0.5, -2.0, -0.8, 0.04],
            lips: 0.32,
            mouth: 0.07,
            eyes: [-0.7, -0.2, 0.6, 0.],
            brows: [6.0, -1.3, -1.4],
            neck: -0.06,
            ..MIDDLE
        },
        Traits {
            jaw: -0.015,
            chin: -0.04,
            chin_at: [-3., -0.5],
            long: -0.02,
            edge: 1.3,
            cheek: 2.6,
            bone: 2.6,
            ridge: -4.4,
            nose: [0.12, -1.2, -4.0, 1.2, 0.20],
            lips: 0.66,
            mouth: 0.02,
            eyes: [0.5, 0.4, 0.6, 0.],
            lashes: 1.,
            brows: [3.8, 1.0, 0.1],
            neck: 0.11,
            ..MIDDLE
        },
    ],
    // Long and older.
    [
        Traits {
            jaw: -0.04,
            chin: -0.05,
            chin_at: [1.5, 1.],
            long: 0.050,
            edge: 1.4,
            cheek: -1.6,
            bone: 1.2,
            ridge: 0.6,
            nose: [0.10, 2.0, 1.6, -0.8, 0.02],
            lips: -0.20,
            mouth: 0.05,
            eyes: [-0.6, -0.9, -0.6, 0.25],
            brows: [4.4, 0., 0.],
            age: 1.,
            ..MIDDLE
        },
        Traits {
            jaw: -0.10,
            chin: -0.16,
            chin_at: [-2., -1.],
            long: 0.005,
            edge: 0.9,
            cheek: 0.2,
            bone: 1.8,
            ridge: -4.0,
            nose: [-0.06, 0.4, -0.6, 0.6, 0.15],
            lips: 0.12,
            mouth: 0.,
            eyes: [0.4, 0., -0.3, 0.15],
            lashes: 0.7,
            brows: [2.5, 1.9, 1.4],
            age: 0.7,
            neck: 0.15,
            ..MIDDLE
        },
    ],
    // Round and soft.
    [
        Traits {
            jaw: 0.035,
            chin: -0.03,
            chin_at: [-4.5, -2.5],
            long: -0.06,
            edge: 0.2,
            cheek: 4.0,
            bone: 1.8,
            ridge: -2.2,
            nose: [0.10, -1.8, -4.8, 0.6, 0.10],
            lips: 0.12,
            mouth: -0.03,
            eyes: [0.1, 1.0, 1.4, 1.],
            brows: [3.5, 2.4, 1.2],
            ..MIDDLE
        },
        Traits {
            jaw: -0.09,
            chin: -0.17,
            chin_at: [-6., -3.],
            long: -0.075,
            edge: 0.,
            cheek: 5.0,
            bone: 1.6,
            ridge: -5.4,
            nose: [-0.06, -2.4, -5.6, 1.8, 0.26],
            lips: 0.36,
            mouth: -0.09,
            eyes: [0.8, 1.5, 1.4, 1.],
            lashes: 0.8,
            brows: [2.5, 2.7, 0.4],
            neck: 0.12,
            ..MIDDLE
        },
    ],
];

impl Traits {
    /// A face between that of the man and that of the woman, on a slight or heavy body.
    pub fn new(face: usize, woman: f32, girth: f32) -> Self {
        let [a, b] = &FACES[face];
        let of = |f: fn(&Self) -> f32| mix(f(a), f(b), woman);
        Self {
            jaw: of(|t| t.jaw) + 0.045 * girth,
            chin: of(|t| t.chin) + 0.03 * girth,
            chin_at: std::array::from_fn(|i| mix(a.chin_at[i], b.chin_at[i], woman)),
            long: of(|t| t.long),
            edge: of(|t| t.edge) - 0.5 * girth,
            cheek: of(|t| t.cheek) + 1.8 * girth,
            bone: of(|t| t.bone),
            ridge: of(|t| t.ridge),
            nose: std::array::from_fn(|i| mix(a.nose[i], b.nose[i], woman)),
            lips: of(|t| t.lips),
            mouth: of(|t| t.mouth),
            eyes: std::array::from_fn(|i| mix(a.eyes[i], b.eyes[i], woman)),
            lashes: of(|t| t.lashes),
            brows: std::array::from_fn(|i| mix(a.brows[i], b.brows[i], woman)),
            age: of(|t| t.age),
            freckles: of(|t| t.freckles),
            neck: of(|t| t.neck) - 0.05 * girth,
            ..MIDDLE
        }
    }

    /// Shape the same landmarks that the lids, eyes, beard and chin strap follow.
    pub fn sculpted(face: usize, woman: f32, girth: f32, sculpt: Sculpt) -> Self {
        let mut t = Self::new(face, woman, girth);
        if sculpt == Sculpt::default() {
            return t;
        }
        if sculpt.0[13] != 0 {
            // The middle step is a balanced face even on either extreme of body
            // shape. The collar still needs the original neck.
            let neck = t.neck;
            t = Self::new(face, 0.5 + 0.5 * sculpt.offset(13), girth);
            t.neck = neck;
            // Past the faces of both, these would leave their range.
            for share in [&mut t.lashes, &mut t.age, &mut t.freckles] {
                *share = share.clamp(0., 1.);
            }
        }
        // Fade in the extra reach between the last two original landmarks.
        // Keep all seven of the original shapes exactly where they were.
        let end = |i: usize, low: f32, high: f32| {
            let x = sculpt.extension(i);
            if x < 0. { -x * low } else { x * high }
        };
        t.jaw_width = 0.12 * sculpt.offset(0) + end(0, -0.19, 0.24);
        t.chin_at[1] += 6. * sculpt.offset(1);
        t.projection = end(1, -15., 26.);
        t.bone += 3.6 * sculpt.offset(2) + end(2, -10., 10.);
        t.broad_arch = sculpt.extension(2).abs().min(1.);
        t.eyes[2] += 3.2 * sculpt.offset(3) + end(3, -8.8, 10.);
        t.eyes[0] += 1.8 * sculpt.offset(4);
        t.eye_height += end(4, -0.46, 0.66);
        t.brows[1] += 4.5 * sculpt.offset(5) + end(5, -6., 12.);
        t.nose[0] += 0.18 * sculpt.offset(6);
        t.nose[2] += 4.5 * sculpt.offset(7);
        // Later landmarks go evenly for three quarters of the way and far in the last one:
        // by `low` and `high` more at their ends.
        let far = |i: usize, even: f32, low: f32, high: f32| {
            let at = sculpt.offset(i);
            let last = ((at.abs() - 0.75) / 0.25).max(0.);
            even * at + last * last * if at < 0. { -low } else { high }
        };
        t.reach = [
            far(14, 3.6, 1.4, 1.5),
            far(15, 3.2, 0.8, 2.4),
            far(14, 0., 6., 13.),
        ];
        // A long nose with its tip down as well would run into the lip.
        let down = t.reach[0] - t.reach[1];
        if down > 5.6 {
            t.reach[0] *= 5.6 / down;
            t.reach[1] *= 5.6 / down;
        }
        // A narrow jaw leaves less room to widen the chin.
        let room = 1. + sculpt.offset(0).clamp(-1., 0.);
        t.chin_width = far(16, 0.20, 0.16, 0.30);
        t.chin_width *= if t.chin_width > 0. { room } else { 1. };
        // A very long face tapers on, down to a chin that would look pinched.
        t.chin_width += 0.007 * far(17, 0., 0., 16.);
        t.long += far(17, 0.05, 0.045, 0.);
        t.drop = far(17, 0., 0., 16.);
        t.cheek += far(18, 4., 3., 10.);
        t.edge += far(19, 1.8, 0.8, 5.);
        t.ridge += far(20, 2.6, 2., 5.5);
        // Never so thin that nothing of them is left.
        t.brows[0] += far(21, 1.5, 0.5, 4.).max(0.9 - t.brows[0]);
        t.brows[2] += far(22, 1.6, 1.2, 3.);
        t.mouth += 0.14 * sculpt.offset(8);
        t.lips += 0.48 * sculpt.offset(9);
        t.stretch = end(8, -0.36, 0.36);
        t.pout = end(9, -1., 1.);
        for (i, amount) in [(10, &mut t.age), (11, &mut t.freckles)] {
            if let Some(at) = sculpt.place(i) {
                *amount = f32::from(at + Sculpt::END) / f32::from(2 * Sculpt::END);
            }
        }
        t
    }

    /// Where a point of the left half of the middle face lies on this one.
    pub fn moved(&self, p: Vec3) -> Vec3 {
        let mut q = p;
        let front = step(0., 60., p.z);
        let near = |x: f32, y: f32, wide: f32, high: f32| {
            bump((Vec2::new(p.x - x, p.y - y) / Vec2::new(wide, high)).length())
        };
        // Jaw and chin.
        let jaw = step(48., -5., p.y) * step(-75., -40., p.y) * step(-50., -10., p.z);
        let chin = step(4., -22., p.y) * step(-70., -46., p.y) * step(36., 58., p.z);
        q.x *= 1. + self.jaw * jaw + (self.chin - 0.5 * self.jaw) * chin * step(40., 10., p.x);
        if self.chin_width != 0. {
            q.x *= 1. + self.chin_width * chin * step(78., 14., p.x);
        }
        // The preset can shape the whole lower face. A jaw edit alone
        // fades out at the corners of the mouth and below the lower lip.
        let sides = step(27., 49., p.x).max(step(-3., -24., p.y));
        let wide = if self.jaw_width.abs() > 0.12 {
            step(62., -4., p.y) * step(-74., -43., p.y) * step(-50., -10., p.z)
        } else {
            jaw
        };
        q.x += p.x * wide * sides * self.jaw_width;
        q.y -= self.chin_at[0] * chin;
        q.z += self.chin_at[1] * chin;
        if self.projection != 0. {
            let tip = step(1., -30., p.y) * step(-72., -45., p.y) * step(5., 85., p.z);
            q.z += self.projection * tip;
        }
        // Its edge stands out from the ear to the chin, over a hollow.
        let rim = curve(
            &[(-20., 3.), (3., -2.), (34., -21.), (62., -35.), (87., -43.)],
            p.z,
        );
        let sides = step(-34., -14., p.z) * step(10., 26., p.x);
        let off = p.y - rim;
        q += Vec3::new(0.9, -0.25, 0.2) * (self.edge * sides * bump((off - 1.) / 13.));
        q -= Vec3::new(0.8, 0., 0.3) * (0.7 * self.edge * sides * bump((off - 24.) / 15.));
        // Cheeks fill out to the side and ahead.
        let cheek = near(46., 20., 40., 46.) * front;
        q += Vec3::new(0.75, 0., 0.66) * (self.cheek * cheek);
        let arch = match self.broad_arch {
            0. => near(62., 55., 26., 22.),
            1. => near(61., 53., 34., 37.),
            t => mix(near(62., 55., 26., 22.), near(61., 53., 34., 37.), t),
        };
        q += Vec3::new(0.85, 0., 0.5) * (self.bone * arch);
        q.z += self.ridge * near(20., 95., 46., 17.) * front;
        // The nose.
        let [wide, long, high, up, flat] = self.nose;
        let side = step(27., 17., p.x) * front;
        q.x *= 1. + wide * side * step(22., 31., p.y) * step(74., 48., p.y);
        let bridge = step(17., 6., p.x) * front;
        q.z += high * bridge * step(33., 52., p.y) * step(98., 80., p.y);
        let foot = side * step(20., 31., p.y) * step(64., 44., p.y);
        q.y -= long * foot;
        q.z += 0.45 * long * foot * step(16., 4., p.x);
        let out = (p.z - 92.).max(0.) * step(20., 14., p.x);
        q.z -= flat * out * step(25., 32., p.y) * step(92., 66., p.y);
        q.y += up * bridge * step(33., 42., p.y) * step(60., 46., p.y);
        if self.reach != [0.; 3] {
            let [long, up, out] = self.reach;
            let foot = step(30., 15., p.x) * front * step(-6., 35., p.y) * step(90., 44., p.y);
            q.y -= long * foot;
            q.z += 0.4 * long * foot * step(18., 4., p.x) * step(22., 33., p.y);
            let tip = step(19., 5., p.x) * front * step(10., 42., p.y) * step(92., 46., p.y);
            q.y += up * tip;
            let whole = step(24., 5., p.x) * front * step(15., 36., p.y) * step(62., 40., p.y);
            q.z += out * whole;
        }
        // The mouth.
        let mouth = step(34., 25., p.x) * step(-9., 0., p.y) * step(25., 18., p.y) * front;
        q.x *= 1. + self.mouth * mouth;
        q.y += self.lips * mouth * (p.y - 8.2) * 0.5 * step(27., 14., p.x);
        q.z += self.lips * mouth * 2.0 * step(24., 8., p.x);
        if self.stretch != 0. || self.pout != 0. {
            // Spread a very wide mouth into the cheek, carrying its
            // corners with it. Keep the vermilion border off the nose.
            let around = step(-20., 3., p.y) * step(33., 15., p.y) * front;
            // Give the corners room on a pinched jaw as well.
            let reach = if self.jaw_width < 0. && self.stretch > 0. {
                61.
            } else {
                52.
            };
            q.x += self.stretch * p.x * step(reach, 25., p.x) * around;
            let full = step(25., 10., p.x) * around * self.pout;
            q.y += full * (p.y - 8.2) * 0.35;
            q.z += full * if full > 0. { 7. } else { 3. };
        }
        // All below the eyes, down to the foot of the neck.
        let low = (68. - p.y).max(0.);
        q.y -= (self.long * low + self.drop * step(70., -22., p.y)) * step(-112., -50., p.y);
        // The neck, around its middle.
        let thin = self.neck * step(-36., -66., p.y);
        q.x *= 1. - thin;
        q.z -= 0.8 * thin * (p.z + 12.);
        // The eyes with all around them.
        let eye = Vec2::new(p.x - 32., p.y - 71.);
        let socket = if self.eyes[2].abs() > 5. {
            // Slide the entire eye, sharing the stretch across the space
            // from the inner corner to the nose and from the outer to the ear.
            let inner = (p.x / 18.).min(1.);
            let outer = ((74. - p.x) / 27.).clamp(0., 1.);
            inner * outer * step(33., 14., eye.y.abs())
        } else {
            step(34., 19., eye.length())
        };
        q.x += self.eyes[2] * socket * front;
        if self.eye_height != 1. {
            let opening = step(26., 9., eye.y.abs()) * step(25., 16., eye.x.abs());
            q.y += (self.eye_height - 1.) * eye.y * opening * front;
        }
        q
    }

    /// A point of the edge of a lid, around the middle of the eye.
    pub fn lid(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        let [open, tilt, _, fold] = self.eyes;
        let upper = step(2.5, 4., y);
        let middle = step(15.5, 6., x.abs());
        // A fold comes down over the inner corner.
        let inner = step(-2., -9., x) * upper;
        [
            x,
            y + upper * middle * open + tilt * x / 15. - fold * (0.5 * upper + 0.9 * inner),
        ]
    }
}
