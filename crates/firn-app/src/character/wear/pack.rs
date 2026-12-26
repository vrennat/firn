//! Backpacks, with straps that lie on the jacket.

use super::cloth::{Hold, Node, Surface, mix, step};
use super::figure::{SIDES, Slice, Trunk};
use super::material::{Material, Slot, Weave, shade};
use super::{Detail, Maker, Style, jacket};
use crate::character::look::Part;
use crate::character::skeleton::Bone;
use glam::{Quat, Vec3};
use std::f32::consts::TAU;

struct Cut {
    /// Lowest and highest point on the 1.80 m skier.
    low: f32,
    high: f32,
    /// Half width and depth, m.
    half: f32,
    deep: f32,
    kind: Kind,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Freeride,
    /// A bright flap over the shoulders and a handle on the strap.
    Airbag,
    /// A rope under the lid and an ice axe outside.
    Tour,
}

const FREERIDE: Cut = Cut {
    low: 1.105,
    high: 1.515,
    half: 0.140,
    deep: 0.122,
    kind: Kind::Freeride,
};
const AIRBAG: Cut = Cut {
    low: 1.085,
    high: 1.535,
    half: 0.150,
    deep: 0.148,
    kind: Kind::Airbag,
};
const TOUR: Cut = Cut {
    low: 1.075,
    high: 1.560,
    half: 0.150,
    deep: 0.160,
    kind: Kind::Tour,
};

pub(super) const STYLES: &[Style] = &[
    Style {
        name: "None",
        make: super::nothing,
    },
    Style {
        name: "Freeride",
        make: |m| make(m, &FREERIDE),
    },
    Style {
        name: "Airbag",
        make: |m| make(m, &AIRBAG),
    },
    Style {
        name: "Tour",
        make: |m| make(m, &TOUR),
    },
];

/// Rigid between the shoulders, softer at the bottom, where the back bends.
fn hold(m: &Maker<'_>, p: Vec3) -> Hold {
    let low = step(1.32, 1.12, m.fig.down(p.y)) * 0.55;
    Hold::of(&[(Bone::Pack, 1. - low), (Bone::Spine2, low)])
}

fn make(m: &mut Maker<'_>, cut: &Cut) {
    let choice = m.choice(Part::Pack);
    let [main, second, trim] = choice.dyes.map(|d| d.linear());
    m.paint(Slot::Pack, Material::of(choice, Weave::Shell).folds(0.009));
    m.paint(
        Slot::PackTrim,
        Material::new([shade(main, 0.35), trim, second], Weave::Shell).folds(0.),
    );
    let size = m.fig.scale;
    let up = |y: f32| m.fig.up(y);
    // A folded hood needs room above.
    let (low, high) = (
        cut.low,
        cut.high - if jacket::hooded(m) { 0.030 } else { 0. },
    );
    let back = |y: f32| {
        let slice = m.outer.at(up(y));
        slice.z - slice.back
    };
    let base = back(1.36).min(back(1.25)) + 0.010 * size;
    let shape = Trunk(
        [
            (0.00, 0.80, 0.50),
            (0.04, 0.94, 0.80),
            (0.14, 1.00, 1.00),
            (0.45, 1.00, 1.06),
            (0.72, 0.96, 0.95),
            (0.90, 0.88, 0.78),
            (0.97, 0.78, 0.62),
            (1.00, 0.62, 0.42),
        ]
        .map(|(t, wide, deep)| Slice {
            y: up(mix(low, high, t)),
            z: base,
            side: cut.half * wide * size,
            front: 0.012,
            back: cut.deep * deep * size,
            square: 0.62,
        })
        .to_vec(),
    );
    let mut s = Surface::default();
    let (rows, cols) = (m.n(20), m.n(32));
    let grid = s.tube(rows, cols, |r, a| {
        let t = r as f32 / (rows - 1) as f32;
        // Denser where top and bottom round off.
        let t = t - 0.10 * (t * TAU).sin();
        let y = mix(low, high, t);
        let p = shape.at(up(y)).at(a);
        let side = p.x.abs() / (cut.half * size);
        let lid = t - 0.76 - 0.05 * side;
        let second = if cut.kind == Kind::Airbag {
            lid + 0.16
        } else {
            0.24 - t
        };
        Node::new(p, Slot::Pack, hold(m, p))
            .cloth(a * 0.12, y)
            .panels(second * 0.4, 0.005 - (lid * 0.42).abs())
            .seam((lid * 0.42).abs().min((side - 0.90).abs() * 0.13))
            .crease(0.35)
            .snow(0.35 + 0.65 * step(0.80, 0.95, t))
    });
    for (row, out, bulge) in [(0, Vec3::NEG_Y, 0.006), (rows - 1, Vec3::Y, 0.008)] {
        let ring: Vec<_> = grid.row(row).take(cols).collect();
        s.cap(&ring, out, bulge * size);
    }
    let rear = |y: f32| base - shape.at(up(y)).back;
    if m.detail != Detail::Far {
        // Pocket on the outside.
        let (y, tall) = match cut.kind {
            Kind::Freeride => (1.245, 0.082),
            Kind::Airbag => (1.215, 0.070),
            Kind::Tour => (1.225, 0.088),
        };
        let at = Vec3::new(0., up(y), rear(y) + 0.004);
        s.lump(
            at,
            Quat::from_rotation_x(-0.04),
            Vec3::new(cut.half * 0.72, tall, 0.026) * size,
            0.45,
            [m.n(9), m.n(16)],
            |u| {
                let zip = (u.y - 0.45) * tall;
                Node::new(Vec3::ZERO, Slot::Pack, hold(m, at))
                    .cloth(u.x * 0.08, y + u.y * tall)
                    .panels(zip, 0.004 - zip.abs())
                    .seam(zip.abs())
                    .crease(0.3)
                    .snow(0.5)
            },
        );
        // Straps that press the load together.
        for sign in SIDES {
            for y in [1.235, high - 0.115] {
                let slice = shape.at(up(y)).grown(0.002);
                let n = m.n(9);
                let path: Vec<_> = (0..n)
                    .map(|i| {
                        let a = sign * mix(1.75, 2.80, i as f32 / (n - 1) as f32);
                        (slice.at(a), slice.out(a))
                    })
                    .collect();
                let on = hold(m, path[0].0);
                s.strap(
                    &path,
                    |_| 0.016 * size,
                    0.0035,
                    |_| Node::new(Vec3::ZERO, Slot::PackTrim, on),
                );
            }
        }
    }
    straps(m, cut, &mut s);
    if cut.kind == Kind::Tour {
        tools(m, cut, &mut s, &rear, up(high));
    } else if m.small() {
        // A loop to carry it by.
        let path = [-1., -0.6, 0., 0.6, 1.].map(|x: f32| {
            let y = up(high) + (0.022 - 0.020 * x * x) * size;
            (Vec3::new(x * 0.032, y, base - 0.018), 0.0055 * size)
        });
        let on = hold(m, path[2].0);
        s.cord(&path, Vec3::Z, 1.3, 7, |_, _| {
            Node::new(Vec3::ZERO, Slot::PackTrim, on).panels(0.2, -0.2)
        });
    }
    m.add(&s);
}

fn straps(m: &Maker<'_>, cut: &Cut, s: &mut Surface) {
    /// Distance of the straps from the middle of the chest, m.
    const APART: f32 = 0.098;
    let size = m.fig.scale;
    // Trousers cover the fleece as far as the chest. Run the harness
    // outside that extra layer, easing back onto the bare shoulders.
    let bib = if super::trousers::bib_over(m) {
        0.014 * size
    } else {
        0.
    };
    let padded = |x, n, extra: f32| {
        let mut path = m.over_shoulder(x, [1.315, 1.455], n, (0.0115 + extra) * size);
        for (point, out) in &mut path {
            *point += *out * (bib * step(1.49, 1.415, m.fig.down(point.y)));
        }
        path
    };
    let strap = |p: Vec3| Node::new(Vec3::ZERO, Slot::PackTrim, m.fig.trunk_hold(p)).snow(0.65);
    for sign in SIDES {
        // Padded, from the top of the pack over the shoulder into the pressed channel.
        let path = padded(sign * APART, m.n(28).max(10), 0.);
        s.strap(
            &path,
            |t| mix(0.053, 0.058, t) * size,
            0.010,
            |r| {
                let t = r as f32 / (path.len() - 1) as f32;
                strap(path[r].0).panels(-0.2, 0.012 - (t - 0.36).abs() * 0.4)
            },
        );
        // A thin one on under the arm to the bottom of the pack.
        let n = m.n(16).max(6);
        let from = m.outer.angle(m.fig.up(1.32), APART * size, true);
        let path: Vec<_> = (0..n)
            .map(|i| {
                let t = i as f32 / (n - 1) as f32;
                let y = m.fig.up(mix(1.330, cut.low + 0.075, t));
                let a = sign * mix(from, 2.45, t.powf(1.15));
                (
                    m.outer.point(y, a, 0.0105 * size + bib),
                    m.outer.at(y).out(a),
                )
            })
            .collect();
        s.strap(&path, |_| 0.021 * size, 0.0035, |r| strap(path[r].0));
    }
    // Across the chest, and across the belly for a heavy pack.
    let mut belts = vec![(
        1.375,
        m.outer.angle(m.fig.up(1.375), APART * size, true),
        0.016,
        0.0115 * size + bib,
    )];
    if cut.kind != Kind::Freeride {
        // Cinched across the waist over the pocket flaps.
        belts.push((cut.low + 0.03, 2.3, 0.032, 0.020 * size + bib));
    }
    for (y, end, wide, lift) in belts {
        let y = m.fig.up(y);
        let n = m.n(21).max(7);
        let path: Vec<_> = (0..n)
            .map(|i| {
                let a = mix(-end, end, i as f32 / (n - 1) as f32);
                (m.outer.point(y, a, lift), m.outer.at(y).out(a))
            })
            .collect();
        s.strap(&path, |_| wide * size, 0.004, |r| strap(path[r].0));
        if m.small() {
            let p = m.outer.point(y, 0., lift + 0.006);
            let on = m.fig.trunk_hold(p);
            let half = Vec3::new(0.017 + wide * 0.3, wide * 0.72, 0.006) * size;
            s.lump(p, Quat::IDENTITY, half, 0.4, [5, 9], |u| {
                Node::new(Vec3::ZERO, Slot::PackTrim, on)
                    .panels(-0.2, 0.2)
                    .seam((u.x - 0.1).abs() * 0.02)
            });
        }
    }
    if cut.kind == Kind::Airbag && m.detail != Detail::Far {
        // The handle that sets it off.
        let path = padded(APART, 24, 0.013);
        let (a, b) = (path[2].0, path[6].0);
        let on = m.fig.trunk_hold(a);
        let line = [0., 0.25, 0.75, 1.].map(|t| (a.lerp(b, t) + Vec3::Z * 0.004, 0.0125 * size));
        s.cord(&line, Vec3::X, 1.2, m.n(9), |_, _| {
            Node::new(Vec3::ZERO, Slot::PackTrim, on)
                .panels(-0.2, 0.2)
                .snow(0.2)
        });
    }
}

/// Rope and ice axe.
fn tools(m: &Maker<'_>, cut: &Cut, s: &mut Surface, rear: &impl Fn(f32) -> f32, high: f32) {
    let size = m.fig.scale;
    let on = Hold::one(Bone::Pack);
    let z = rear(1.45) + 0.055 * size;
    for k in 0..3 {
        let k = k as f32;
        let n = m.n(15);
        let path: Vec<_> = (0..n)
            .map(|i| {
                let u = i as f32 / (n - 1) as f32 * 2. - 1.;
                let p = Vec3::new(
                    u * (0.100 - 0.008 * k),
                    0.018 - 0.075 * u.powi(4) + 0.011 * k,
                    -0.030 + 0.024 * k,
                );
                (Vec3::new(0., high, z) + p * size, 0.0085 * size)
            })
            .collect();
        s.cord(&path, Vec3::Z, 1., m.n(7), |r, _| {
            Node::new(Vec3::ZERO, Slot::PackTrim, on)
                .panels(-0.2, 0.2 - 0.4 * (r % 2) as f32)
                .snow(0.9)
        });
    }
    // Shaft up the left side, head on top.
    let x = cut.half * 0.62 * size;
    let line = |y: f32, off: f32| Vec3::new(x, m.fig.up(y), rear(y.clamp(1.2, 1.44)) - off * size);
    let shaft =
        [(1.12, 0.012), (1.30, 0.016), (1.53, 0.014)].map(|(y, off)| (line(y, off), 0.0074 * size));
    s.cord(&shaft, Vec3::X, 1.3, m.n(7), |r, _| {
        Node::new(Vec3::ZERO, Slot::PackTrim, hold(m, shaft[r].0)).panels(0.2, -0.2)
    });
    let top = line(1.535, 0.014);
    let pick = [
        (-0.105, -0.030, 0.002),
        (-0.055, 0.002, 0.006),
        (0., 0., 0.009),
        (0.045, 0.002, 0.010),
        (0.060, 0., 0.008),
    ]
    .map(|(x, y, r)| (top + Vec3::new(x, y, 0.) * size, r));
    s.cord(&pick, Vec3::Z, 0.5, m.n(7), |_, _| {
        Node::new(Vec3::ZERO, Slot::Steel, on).snow(0.4)
    });
}
