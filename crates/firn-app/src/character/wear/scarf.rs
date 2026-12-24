//! Scarves. The long one streams from the scarf bones.

use super::cloth::{Hold, Node, Surface, mix, noise, step};
use super::material::{Material, Slot, Weave};
use super::{Maker, Style, jacket};
use crate::character::look::Part;
use crate::character::skeleton::Bone;
use glam::{Vec2, Vec3};
use std::f32::consts::TAU;

pub(super) const STYLES: &[Style] = &[
    Style {
        name: "None",
        make: super::nothing,
    },
    Style {
        name: "Long",
        make: long,
    },
    Style {
        name: "Loop",
        make: |m| {
            paint(m, Weave::Knit);
            let mut s = Surface::default();
            wrap(m, &mut s, 1.25);
            m.add(&s);
        },
    },
    Style {
        name: "Bandana",
        make: bandana,
    },
];

fn paint(m: &mut Maker<'_>, weave: Weave) {
    m.paint(Slot::Scarf, Material::of(m.choice(Part::Scarf), weave));
}

/// Height of the middle of the wrap on the 1.80 m skier.
const NECK: f32 = 1.612;

/// Two turns of soft cloth over the collar.
fn wrap(m: &Maker<'_>, s: &mut Surface, full: f32) {
    let size = m.fig.scale;
    let hood = f32::from(jacket::hooded(m)) * 0.008;
    let neck = m.outer.at(m.fig.up(NECK));
    let (rows, cols) = (m.n(12), m.n(30));
    for (rise, out, seed) in [(-0.012, 0.010, 0.3), (0.018, 0.002, 2.4)] {
        // The section goes around in `k`, the wrap in `lon`.
        s.tube(rows + 1, cols, |k, lon| {
            let a = k as f32 / rows as f32 * TAU;
            let (si, co) = a.sin_cos();
            let slack = noise(Vec2::new(lon.sin() * 2. + seed, lon.cos() * 2. + 5.)) - 0.5;
            let thick = (0.021 + 0.010 * slack) * full;
            let crease = 0.0028 * (a * 5. + lon * 2. + seed).sin();
            let slope = 0.012 * (lon + seed).sin() - 0.014 * lon.cos().max(0.);
            let away = out + hood + 0.004 + (si * 0.72 + 0.5) * thick + crease;
            let high = rise + slope + co * thick * 1.15;
            let p = neck.at(lon) + (neck.out(lon) * away + Vec3::Y * high) * size;
            let on = m.fig.trunk_hold(p).mix(Hold::one(Bone::Neck), 0.55);
            Node::new(p, Slot::Scarf, on)
                .cloth(lon * 0.13, a * 0.03 + rise * 3.)
                .crease(0.5)
                .snow(0.35 + 0.6 * co.max(0.))
                .open(mix(0.6, 1., step(-0.6, 0.5, si)))
        });
    }
}

fn long(m: &mut Maker<'_>) {
    paint(m, Weave::Knit);
    let mut s = Surface::default();
    wrap(m, &mut s, 1.);
    let joints = [Bone::Scarf0, Bone::Scarf1, Bone::Scarf2, Bone::Scarf3]
        .map(|b| m.skeleton.bind[b.idx()].p.as_vec3());
    let along = |t: f32| {
        let i = (t.floor() as usize).min(3);
        let next = joints.get(i + 1).copied();
        let next = next.unwrap_or(joints[3] * 2. - joints[2]);
        joints[i].lerp(next, t - i as f32)
    };
    let size = m.fig.scale;
    let start = joints[0] + Vec3::new(-0.030, 0.052, 0.050) * size;
    let across = Vec3::new(0.80, 0.42, 0.42).normalize();
    let up = Vec3::new(-0.25, 0.80, -0.55).normalize();
    let (rows, cols) = (m.n(28), m.n(9));
    // Two tails of different length, one behind the other.
    for (end, side) in [(4.6, 0.), (3.1, 1.)] {
        for under in [false, true] {
            let face: f32 = if under { -0.0035 } else { 0.0035 };
            s.sheet(rows, cols, up * face.signum(), |r, c| {
                let t = r as f32 / (rows - 1) as f32 * end;
                let u = c as f32 / (cols - 1) as f32 * 2. - 1.;
                let middle = if t < 0.6 {
                    start.lerp(along(0.6), t / 0.6)
                } else {
                    along(t)
                };
                let wide = mix(0.034, 0.052, step(0., 1.6, t));
                let ripple = 0.012 * (t * 3.1 + side * 2.).sin() * step(0.4, 1.5, t)
                    + 0.008 * (u * 2.4 + t).sin();
                let shift = u * wide + side * 0.030 * step(0.3, 1.5, t);
                let p = middle + (across * shift + up * (ripple - side * 0.018)) * size + up * face;
                let share = |i: f32| (1. - (t - 0.15 - i).abs()).max(0.);
                let hold = Hold::of(&[
                    (Bone::Spine3, step(0.55, 0.05, t) * 0.9),
                    (Bone::Scarf0, share(0.) + 0.001),
                    (Bone::Scarf1, share(1.)),
                    (Bone::Scarf2, share(2.)),
                    (Bone::Scarf3, if t > 3.15 { 1. } else { share(3.) }),
                ]);
                // Bands near the end.
                let last = (end - t) * 0.12;
                let bands = (0.050 - (last - 0.090).abs()).max(0.022 - (last - 0.174).abs());
                Node::new(p, Slot::Scarf, hold)
                    .cloth(u * wide, t * 0.11)
                    .panels(bands, 0.026 - last)
                    .crease(0.35)
                    .snow(0.5)
                    .open(if under { 0.7 } else { 1. })
            });
        }
    }
    m.add(&s);
}

/// A folded square with its point on the chest.
fn bandana(m: &mut Maker<'_>) {
    paint(m, Weave::Shell);
    let mut s = Surface::default();
    let size = m.fig.scale;
    wrap(m, &mut s, 0.62);
    let (rows, cols) = (m.n(13), m.n(21));
    s.sheet(rows, cols, Vec3::Z, |r, c| {
        let v = r as f32 / (rows - 1) as f32;
        let u = c as f32 / (cols - 1) as f32 * 2. - 1.;
        let a = u * 1.25 * (1. - 0.96 * v);
        let y = m.fig.up(mix(NECK - 0.010, 1.455, v));
        let fold = 0.008 * (u * 7. + v * 3.).sin() * (1. - v * 0.6);
        let p = m
            .outer
            .point(y, a, (0.013 + 0.012 * (1. - v) + fold) * size);
        let edge = (1. - u.abs()) * (1. - v) * 0.12;
        Node::new(p, Slot::Scarf, m.fig.trunk_hold(p))
            .cloth(p.x, p.y)
            .panels(0.010 - edge, -0.2)
            .crease(0.7)
            .snow(0.6)
    });
    m.add(&s);
}
