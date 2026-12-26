//! The head under hats and hair: skull, face, ears and eyes, and the domes
//! that hats and hair are made from.
//!
//! In the head's own frame the crown is at y 0.185, the eyes at 0.066, the
//! chin at -0.05, the nose points along +Z.

use super::cloth::{Hold, Node, Surface, curve, step};
use super::figure::{SIDES, Slice, Trunk};
use super::material::Slot;
use super::{Detail, Maker};
use crate::character::skeleton::Bone;
use glam::{Quat, Vec2, Vec3};
use std::f32::consts::PI;

/// Adult head scale (~7.5 heads tall on the 1.80 m skier).
const SIZE: f32 = 1.005;

pub(super) struct Head {
    pub origin: Vec3,
    pub size: f32,
    pub skull: Trunk,
}

impl Head {
    pub fn new(m: &Maker<'_>) -> Self {
        #[rustfmt::skip]
        let rows = [
            // y       z       side   front  back   square
            (-0.053, 0.012, 0.025, 0.055, 0.051, 1.0),
            (-0.044, 0.005, 0.039, 0.073, 0.059, 0.94),
            (-0.024, 0.000, 0.053, 0.083, 0.071, 0.92),
            (-0.006, 0.000, 0.059, 0.087, 0.080, 0.92),
            ( 0.015, 0.000, 0.063, 0.086, 0.085, 0.95),
            ( 0.050, 0.000, 0.070, 0.085, 0.094, 0.90),
            ( 0.085, 0.000, 0.074, 0.090, 0.100, 0.93),
            ( 0.120, 0.000, 0.074, 0.088, 0.100, 0.96),
            ( 0.148, 0.000, 0.066, 0.075, 0.089, 1.0),
            ( 0.170, 0.000, 0.047, 0.052, 0.065, 1.0),
            ( 0.183, 0.000, 0.022, 0.025, 0.030, 1.0),
        ];
        // Vary the cheeks and lower jaw with the chosen build. Leave
        // the hat band, ears and goggles on the same fittings.
        let girth = m.look.body.girth();
        let frame = m.look.body.frame();
        Self {
            origin: m.fig.head,
            size: m.fig.small * SIZE,
            skull: Trunk(
                rows.iter()
                    .map(|&(y, z, side, front, back, square)| Slice {
                        y,
                        z,
                        side: side
                            * (1.
                                + 0.08 * girth * step(0.075, -0.025, y)
                                + 0.10 * frame * step(0.025, -0.04, y)),
                        front,
                        back,
                        square: square - 0.075 * frame * step(0.04, -0.02, y),
                    })
                    .collect(),
            ),
        }
    }

    pub fn to(&self, p: Vec3) -> Vec3 {
        self.origin + p * self.size
    }

    pub fn hold(&self) -> Hold {
        Hold::one(Bone::Head)
    }

    /// For cloth that runs from the head down the neck. `y` in the head's frame.
    pub fn neck_hold(&self, y: f32) -> Hold {
        let low = step(-0.02, -0.10, y);
        let base = step(-0.09, -0.17, y);
        Hold::of(&[
            (Bone::Head, 1. - low),
            (Bone::Neck, low * (1. - base)),
            (Bone::Spine3, low * base),
        ])
    }

    /// Skin of the face at a height and an angle, with nose, sockets and lips.
    pub fn face(&self, y: f32, a: f32, lift: f32) -> Vec3 {
        let slice = self.skull.at(y);
        let mut p = slice.at(a) + slice.out(a) * lift;
        if a.cos() > 0. {
            let x = p.x;
            let bump = |at: f32, wide: f32| (-((x - at) / wide).powi(2)).exp();
            let nose = curve(
                &[
                    (0.005, 0.),
                    (0.016, 0.006),
                    (0.022, 0.018),
                    (0.028, 0.021),
                    (0.034, 0.019),
                    (0.062, 0.006),
                    (0.080, 0.),
                ],
                y,
            );
            let wide = 0.010 + 0.003 * step(0.05, 0.022, y);
            p.z += nose * bump(0., wide);
            let pair = |at: f32, width| bump(at, width) + bump(-at, width);
            let band = |at: f32, width| step(width, 0., (y - at).abs());
            p.z += 0.008 * band(0.024, 0.011) * pair(0.013, 0.006);
            p.z -= 0.0018 * band(0.018, 0.012) * pair(0.020, 0.005);
            p.z += 0.0017 * band(0.010, 0.013) * pair(0.005, 0.003);
            // Cheekbones support the lower lid; deeper sockets set the eyes back
            // under a defined brow ridge.
            p.z += 0.0075 * band(0.042, 0.032) * pair(0.042, 0.022);
            p.z -= 0.0125 * band(0.066, 0.022) * pair(0.030, 0.020);
            p.z += 0.0040 * band(0.064, 0.011) * pair(0.030, 0.013);
            p.z += 0.0085 * band(0.082, 0.016) * pair(0.027, 0.024);
            // Calm, muted resting lips and structured chin.
            let u = (x / 0.023).clamp(-1., 1.);
            let mouth = -0.007 + 0.0010 * u * u + 0.0004 * u;
            p.z += 0.0020 * band(mouth, 0.016) * bump(0., 0.023);
            p.z += 0.0024 * band(mouth + 0.0025, 0.0055) * pair(0.006, 0.009);
            p.z += 0.0022 * band(mouth - 0.0035, 0.0055) * bump(0., 0.015);
            p.z -= 0.0022 * band(mouth, 0.008) * pair(0.023, 0.006);
            p.z += 0.0065 * band(-0.035, 0.016) * bump(0., 0.022);
        }
        p
    }
}

/// Skull, neck, ears and eyes.
pub(super) fn head(m: &mut Maker<'_>, eyes: bool) {
    let h = Head::new(m);
    let mut s = Surface::default();
    let (rows, cols) = if m.small() {
        (m.n(41), m.n(50))
    } else {
        (m.n(26), m.n(36))
    };
    let grid = s.tube(rows, cols, |r, a| {
        let v = r as f32 / (rows - 1) as f32;
        let y = curve(
            &[(0., -0.056), (0.11, -0.024), (0.78, 0.103), (1., 0.183)],
            v,
        );
        let a = a - if m.small() { 0.54 } else { 0.32 } * a.sin();
        let p = h.face(y, a, 0.);
        // The first channel masks the front of the skull. The second
        // tells the shader when the lids are visible past the eyewear.
        let socket_shade = if a.cos() > 0.2 {
            0.24 * step(0.022, 0., (y - 0.068).abs())
                * step(0.026, 0.006, (p.x.abs() - 0.030).abs())
        } else {
            0.
        };
        Node::new(h.to(p), Slot::Skin, h.hold())
            .cloth(p.x, y)
            .panels(a.cos() * 0.20 - 0.075, if eyes { 0.1 } else { -0.1 })
            .snow(0.1)
            .open(1. - 0.3 * step(-0.02, -0.05, y) - socket_shade)
    });
    let top: Vec<_> = grid.row(rows - 1).take(cols).collect();
    s.cap(&top, Vec3::Y, 0.004);
    let low: Vec<_> = grid.row(0).take(cols).collect();
    s.cap(&low, Vec3::NEG_Y, 0.004);
    // Neck, flaring into the trapezius inside the collar.
    let (rows, cols) = (4, m.n(16));
    s.tube(rows, cols, |r, a| {
        let t = r as f32 / (rows - 1) as f32;
        let y = 0.03 - 0.175 * t;
        let (si, co) = a.sin_cos();
        let rx = 0.055 + 0.013 * t * t;
        let rz = 0.056 + 0.011 * t * t;
        let p = Vec3::new(si * rx, y, -0.014 + co * rz + 0.09 * y);
        Node::new(h.to(p), Slot::Skin, h.neck_hold(y))
            .snow(0.)
            .open(0.55)
    });
    if m.detail == Detail::Far {
        m.add(&s);
        return;
    }
    for sign in SIDES {
        // Ears.
        let turn = Quat::from_rotation_y(sign * 0.35) * Quat::from_rotation_z(sign * -0.12);
        s.lump(
            h.to(Vec3::new(sign * 0.076, 0.052, -0.006)),
            turn,
            Vec3::new(0.007, 0.030, 0.018) * h.size,
            0.85,
            [m.n(7), m.n(9)],
            |_| Node::new(Vec3::ZERO, Slot::Skin, h.hold()).snow(0.),
        );
    }
    m.add(&s);
}

/// The upper part of an egg around the skull: the shape of hats, helmets and
/// short hair. Longitude 0 is in front, latitude 0 level with its middle.
#[derive(Clone, Copy, Debug)]
pub(super) struct Dome {
    pub centre: Vec3,
    /// Half widths: side, up, front, back.
    pub half: [f32; 4],
}

impl Dome {
    pub fn at(&self, lon: f32, lat: f32) -> Vec3 {
        let [side, up, front, back] = self.half;
        let (si, co) = lon.sin_cos();
        let deep = if co > 0. { front } else { back };
        self.centre + Vec3::new(si * lat.cos() * side, lat.sin() * up, co * lat.cos() * deep)
    }

    pub fn out(&self, lon: f32, lat: f32) -> Vec3 {
        let [side, up, front, back] = self.half;
        let deep = if lon.cos() > 0. { front } else { back };
        ((self.at(lon, lat) - self.centre) / Vec3::new(side, up, deep).powf(2.)).normalize()
    }

    /// Latitude of a height.
    pub fn level(&self, y: f32) -> f32 {
        ((y - self.centre.y) / self.half[1]).clamp(-1., 1.).asin()
    }

    /// Sews the dome from its edge, at heights `edge(lon)`, to the crown.
    /// `shape(lon, up, p)` moves a point and says what it is made of, `up`
    /// going from 0 at the edge to 1 at the crown.
    pub fn sew(
        &self,
        h: &Head,
        s: &mut Surface,
        [rows, cols]: [usize; 2],
        edge: impl Fn(f32) -> f32,
        shape: impl Fn(f32, f32, Vec3) -> Node,
    ) -> super::cloth::Grid {
        let grid = s.tube(rows, cols, |r, lon| {
            let v = r as f32 / (rows as f32 - 0.5);
            let low = self.level(edge(lon));
            let lat = low + (PI / 2. - low) * v;
            let mut n = shape(lon, v, self.at(lon, lat));
            n.p = h.to(n.p);
            // Rings of a pattern run level, whatever the edge does.
            n.cloth = Vec2::new(fold(lon) * 0.1, lat * 0.115);
            n
        });
        let top: Vec<_> = grid.row(rows - 1).take(cols).collect();
        s.cap(&top, Vec3::Y, 0.001);
        grid
    }
}

/// Angle folded into -pi to pi, 0 in front.
pub(super) fn fold(lon: f32) -> f32 {
    lon - (lon / (2. * PI)).round() * 2. * PI
}
