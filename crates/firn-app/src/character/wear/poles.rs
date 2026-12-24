//! Ski poles. In the pole's own frame the hand is at the origin and the tip
//! at `-pole_len` down Y.

use super::cloth::{Hold, Node, Surface, mix, step};
use super::material::{Material, RUBBER, STEEL, Slot, Weave, shade};
use super::{Detail, Maker, Style};
use crate::character::look::Part;
use crate::character::skeleton::Bone;
use glam::Vec3;
use std::f32::consts::TAU;

struct Cut {
    /// Radius of the shaft at the grip, m.
    shaft: f32,
    /// Radius of the basket and how many arms it has.
    basket: f32,
    arms: usize,
    /// Straps for the wrists.
    strap: bool,
    /// A long foam sleeve under the grip.
    sleeve: bool,
}

const FREERIDE: Cut = Cut {
    shaft: 0.0078,
    basket: 0.054,
    arms: 6,
    strap: true,
    sleeve: false,
};
const RACE: Cut = Cut {
    shaft: 0.0070,
    basket: 0.030,
    arms: 0,
    strap: true,
    sleeve: false,
};
const TOURING: Cut = Cut {
    shaft: 0.0085,
    basket: 0.050,
    arms: 4,
    strap: false,
    sleeve: true,
};

pub(super) const STYLES: &[Style] = &[
    Style {
        name: "Freeride",
        make: |m| make(m, &FREERIDE),
    },
    Style {
        name: "Race",
        make: |m| make(m, &RACE),
    },
    Style {
        name: "Touring",
        make: |m| make(m, &TOURING),
    },
];

fn make(m: &mut Maker<'_>, cut: &Cut) {
    let [shaft, grip, basket] = m.choice(Part::Poles).dyes.map(|d| d.linear());
    m.paint(
        Slot::PoleShaft,
        Material::new([shaft, shade(shaft, 0.3), STEEL], Weave::Smooth)
            .gloss(0.75)
            .metal(0.35),
    );
    m.paint(
        Slot::PoleGrip,
        Material::new([grip, RUBBER, RUBBER], Weave::Smooth).gloss(0.15),
    );
    m.paint(
        Slot::Basket,
        Material::plain(basket, Weave::Smooth).gloss(0.4),
    );
    let mut s = Surface::default();
    for side in 0..2 {
        let bone = [Bone::PoleL, Bone::PoleR][side];
        let at = m.skeleton.bind[bone.idx()].p.as_vec3();
        let node = |slot| Node::new(Vec3::ZERO, slot, Hold::one(bone)).snow(0.15);
        let length = m.skeleton.pole_len as f32;
        let cols = m.n(9).max(4);
        let y = |y: f32| at + Vec3::NEG_Y * y;
        // Shaft with a band near the top.
        let marks: &[f32] = if m.small() {
            &[0.02, 0.2, 0.55, 0.9, 1.]
        } else {
            &[0.02, 1.]
        };
        let end = length - 0.055;
        let path: Vec<_> = (marks.iter())
            .map(|&t| (y(t * end), cut.shaft * mix(1., 0.72, t)))
            .collect();
        s.cord(&path, Vec3::X, 1., cols, |r, _| {
            let t = marks[r];
            node(Slot::PoleShaft)
                .panels(0.10 - (t - 0.36).abs(), -0.2)
                .cloth(0., t)
        });
        // Steel tip.
        let path = [
            (y(end - 0.03), 0.0062),
            (y(length - 0.02), 0.0055),
            (y(length), 0.0022),
        ];
        s.cord(&path, Vec3::X, 1., cols, |_, _| {
            node(Slot::PoleShaft).panels(-0.2, 0.2)
        });
        // Grip shaped for four fingers.
        let rows = m.n(13);
        let path: Vec<_> = (0..rows)
            .map(|i| {
                let t = i as f32 / (rows - 1) as f32;
                let along = mix(-0.076, 0.070, t);
                let ring = 0.0014 * (t * 4. * TAU).cos() * step(0.2, 0.3, t);
                let head = 0.0075 * step(0.24, 0.10, t);
                (y(along), (0.0135 + ring + head) * m.fig.small)
            })
            .collect();
        s.cord(&path, Vec3::X, 0.9, cols, |r, _| {
            let t = r as f32 / (rows - 1) as f32;
            node(Slot::PoleGrip).panels(0.03 - t.min(0.2), -0.2)
        });
        if cut.sleeve {
            let path = [
                (y(0.08), 0.0125),
                (y(0.10), 0.0135),
                (y(0.27), 0.0130),
                (y(0.28), 0.010),
            ];
            s.cord(&path, Vec3::X, 1., cols, |_, _| {
                node(Slot::PoleGrip).panels(0.2, -0.2)
            });
        }
        // Basket: a dish with arms and a rim.
        if m.detail != Detail::Far {
            let deep = length - 0.085;
            let n = m.n(18).max(8);
            let rows = [
                (0.010, -0.018),
                (0.016, -0.004),
                (cut.basket * 0.55, 0.003),
                (cut.basket, 0.),
            ];
            let hub = s.tube(4, n, |r, a| {
                let (radius, up) = rows[r];
                let petals = if cut.arms > 0 && r == 3 {
                    1. - 0.10 * (a * cut.arms as f32).cos().max(0.)
                } else {
                    1.
                };
                let (si, co) = a.sin_cos();
                let mut n = node(Slot::Basket).snow(0.8);
                n.p = y(deep + up) + Vec3::new(si, 0., co) * radius * petals;
                n
            });
            let rim: Vec<_> = hub.row(3).collect();
            s.lip(&rim, Vec3::NEG_Y, 0.004, 0.006, Slot::Basket);
            let rim: Vec<_> = hub.row(3).take(n).collect();
            s.cap(&rim, Vec3::NEG_Y, -0.004);
        }
        if cut.strap && m.small() {
            // A loop from the head of the grip around the wrist.
            let n = 11;
            let path: Vec<_> = (0..n)
                .map(|i| {
                    let a = i as f32 / (n - 1) as f32 * TAU;
                    let hang = (1. - a.cos()) * 0.5;
                    let p = Vec3::new(a.sin() * 0.017, 0.060 - hang * 0.085, -0.012 - hang * 0.022);
                    (at + p, Vec3::new(0., 0.5, -1.))
                })
                .collect();
            s.strap(
                &path,
                |_| 0.013,
                0.0015,
                |_| node(Slot::PoleGrip).panels(0.2, -0.2),
            );
        }
    }
    m.add(&s);
}
