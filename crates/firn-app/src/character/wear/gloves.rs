//! Gloves, closed around the grip of a pole.
//!
//! In the hand's own frame the wrist is at the origin, the fingers point down
//! -Y, the thumb is on the +Z side and the shaft runs along Z.

use super::cloth::{Hold, Node, Surface, mix, step};
use super::figure::SIDES;
use super::material::{Material, Slot, Weave, shade};
use super::{Detail, Maker, Style};
use crate::character::look::Part;
use crate::character::skeleton::Bone;
use glam::{Vec2, Vec3};

struct Cut {
    /// How far the cuff reaches up the forearm, m, and its room there.
    cuff: f32,
    room: f32,
    /// Fingers together.
    mitten: bool,
    /// Pads over the knuckles.
    guard: bool,
    weave: Weave,
}

const GAUNTLET: Cut = Cut {
    cuff: 0.115,
    room: 0.042,
    mitten: false,
    guard: false,
    weave: Weave::Shell,
};
const SHORT: Cut = Cut {
    cuff: 0.035,
    room: 0.010,
    mitten: false,
    guard: true,
    weave: Weave::Leather,
};
const MITTEN: Cut = Cut {
    cuff: 0.095,
    room: 0.040,
    mitten: true,
    guard: false,
    weave: Weave::Leather,
};

pub(super) const STYLES: &[Style] = &[
    Style {
        name: "Gauntlet",
        make: |m| sew(m, &GAUNTLET),
    },
    Style {
        name: "Short",
        make: |m| sew(m, &SHORT),
    },
    Style {
        name: "Mitten",
        make: |m| sew(m, &MITTEN),
    },
];

/// Where the shaft passes, in the hand's frame.
pub(super) const GRIP: Vec3 = Vec3::new(0., -0.075, 0.02);

fn sew(m: &mut Maker<'_>, cut: &Cut) {
    let choice = m.choice(Part::Gloves);
    m.paint(Slot::Gloves, Material::of(choice, cut.weave));
    m.paint(
        Slot::Palm,
        Material::plain(shade(choice.dyes[0].linear(), 0.45), Weave::Leather),
    );
    let mut s = Surface::default();
    for side in 0..2 {
        glove(m, cut, &mut s, side);
    }
    m.add(&s);
}

fn glove(m: &Maker<'_>, cut: &Cut, s: &mut Surface, side: usize) {
    let hand = [Bone::HandL, Bone::HandR][side];
    let bind = m.skeleton.bind[hand.idx()];
    let (origin, turn) = (
        bind.p.as_vec3(),
        crate::character::skeleton::dquat_to_quat(bind.q),
    );
    // The back of the hand faces away from the body.
    let out = SIDES[side];
    let size = m.fig.small;
    let to = |p: Vec3| origin + turn * (Vec3::new(p.x * out, p.y, p.z) * size);
    let hold = Hold::one(hand);
    let node = |slot: Slot| Node::new(Vec3::ZERO, slot, hold).snow(0.75).crease(0.15);
    let near = m.detail == Detail::Near;

    // Palm and back of the hand: a box that narrows to the wrist.
    let rows = m.n(9);
    let cols = m.n(16);
    let grid = s.tube(rows, cols, |r, a| {
        let t = r as f32 / (rows - 1) as f32;
        let y = mix(0.018, -0.082, t);
        let wide = mix(0.034, 0.047, step(0.0, 0.55, t)) - 0.007 * step(0.8, 1., t);
        let thick = mix(0.029, 0.021, step(0., 0.7, t)) - 0.006 * step(0.85, 1., t);
        let (si, co) = a.sin_cos();
        let square = |v: f32| v.signum() * v.abs().powf(0.75);
        let x = 0.021 * step(0., 0.8, t) + square(si) * thick;
        let z = 0.012 * step(0., 0.7, t) + square(co) * wide;
        let outside = si;
        let mut n = node(if outside < -0.35 {
            Slot::Palm
        } else {
            Slot::Gloves
        })
        .cloth(a * 0.04, y)
        .seam((outside + 0.35).abs() * 0.03)
        .panels(
            if cut.guard {
                -0.2
            } else {
                0.026 - Vec2::new(z - 0.012, y + 0.028).length()
            },
            -0.2,
        );
        n.p = to(Vec3::new(x, y, z));
        n
    });
    let ring: Vec<_> = grid.row(rows - 1).take(cols).collect();
    s.cap(&ring, turn * Vec3::NEG_Y, 0.004);

    // Fingers go around the shaft from the knuckles back to the palm.
    let around = |a: f32, z: f32, r: f32| Vec3::new(r * a.cos(), GRIP.y - r * a.sin(), z);
    let steps = m.n(9);
    let bent = |i: usize| mix(-0.35, 3.75, i as f32 / (steps - 1) as f32);
    if cut.mitten || !near {
        let grid = s.tube(steps, m.n(12), |i, a| {
            let (si, co) = a.sin_cos();
            let square = |v: f32| v.signum() * v.abs().powf(0.65);
            let end = 1. - 0.35 * step(0.75, 1., i as f32 / (steps - 1) as f32);
            let r = 0.032 + square(co) * 0.0155 * end;
            let z = 0.013 + square(si) * 0.047 * end;
            let mut n = node(Slot::Gloves).cloth(z, bent(i) * 0.03).crease(0.5);
            n.p = to(around(bent(i), z, r));
            n
        });
        for (row, back) in [(0, 1.), (steps - 1, -1.)] {
            let ring: Vec<_> = grid.row(row).take(grid.cols - 1).collect();
            let a = bent(row);
            let ahead = turn * Vec3::new(a.sin() * out, a.cos(), 0.) * back;
            s.cap(&ring, ahead, 0.006);
        }
    } else {
        for (i, z) in [0.0485, 0.0245, 0.0005, -0.0225].into_iter().enumerate() {
            let r = [0.0130, 0.0136, 0.0132, 0.0118][i];
            let path: Vec<_> = (0..steps)
                .map(|k| {
                    let tip = 1. - 0.18 * step(0.7, 1., k as f32 / (steps - 1) as f32);
                    // Knuckles stand out a little.
                    let joint = 1. + 0.10 * (bent(k) * 2. + 0.4).cos();
                    (to(around(bent(k), z, 0.0315)), r * tip * joint * size)
                })
                .collect();
            s.cord(&path, turn * Vec3::Z, 1., 9, |k, a| {
                node(Slot::Gloves)
                    .cloth(a * 0.012, bent(k) * 0.03)
                    .crease(0.3)
                    .seam(0.25)
            });
        }
    }
    // The thumb lies across the fingers.
    let path = [
        (Vec3::new(0.004, -0.012, 0.040), 0.0155),
        (Vec3::new(-0.014, -0.036, 0.052), 0.0155),
        (Vec3::new(-0.032, -0.060, 0.050), 0.0145),
        (Vec3::new(-0.045, -0.084, 0.040), 0.0135),
        (Vec3::new(-0.044, -0.101, 0.030), 0.0105),
    ];
    let path = path.map(|(p, r)| (to(p), r * size));
    s.cord(&path, turn * Vec3::Z, 1.05, m.n(9), |_, _| {
        node(Slot::Gloves).crease(0.3)
    });

    if cut.guard && near {
        for (z, w) in [
            (0.0475, 0.011),
            (0.0235, 0.0115),
            (-0.0005, 0.011),
            (-0.023, 0.010),
        ] {
            s.lump(
                to(Vec3::new(0.0385, -0.056, z)),
                turn,
                Vec3::new(0.007, 0.016, w) * size,
                0.55,
                [5, 8],
                |_| node(Slot::Gloves).panels(0.2, -0.2).crease(0.),
            );
        }
    }

    // Cuff, over the end of the sleeve or just under it.
    let rows = m.n(9).max(3);
    let cols = m.n(18);
    let sleeve = m.fig.arm_girth(1.85);
    let grid = s.tube(rows, cols, |r, a| {
        let t = r as f32 / (rows - 1) as f32;
        let along = mix(-0.020, cut.cuff, t);
        let flare = if cut.cuff > 0.05 {
            step(-0.05, 0.42, t)
        } else {
            step(0.15, 0.75, t)
        };
        let radius = mix(0.036 * size, sleeve + cut.room * m.fig.scale, flare)
            - 0.003 * step(0.3, 0.05, (t - 0.28).abs()) * size;
        let (si, co) = a.sin_cos();
        let p = Vec3::new(si * radius * 0.94, along, co * radius * 1.04);
        let hold = m.fig.arm_hold(2. - along.max(0.) / 0.28, side);
        Node::new(origin + turn * p, Slot::Gloves, hold)
            .cloth(a * 0.05, along)
            .panels(
                if cut.cuff > 0.05 {
                    along - cut.cuff * 0.42
                } else {
                    -0.2
                },
                0.010 - (1. - t) * cut.cuff,
            )
            .seam((t - 0.30).abs() * 0.09)
            .crease(0.35)
            .snow(0.9)
    });
    let last: Vec<_> = grid.row(rows - 1).collect();
    s.lip(&last, turn * Vec3::NEG_Y, 0.03, 0.003, Slot::Palm);
    if near && cut.cuff > 0.05 {
        // A strap that closes the wrist.
        let n = 15;
        let y = 0.014;
        let path: Vec<_> = (0..n)
            .map(|i| {
                let a = mix(-0.8, 3.6, i as f32 / (n - 1) as f32);
                let (si, co) = a.sin_cos();
                let r = 0.0415 * size;
                let dir = turn * Vec3::new(si * out, 0., co);
                (origin + dir * r + turn * Vec3::Y * y * size, dir)
            })
            .collect();
        s.strap(
            &path,
            |_| 0.017 * size,
            0.004,
            |_| node(Slot::Gloves).panels(-0.2, 0.2).crease(0.),
        );
    }
}
