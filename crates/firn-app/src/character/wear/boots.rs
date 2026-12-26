//! Ski boots. They keep the size of the simulation whoever wears them.

use super::cloth::{Hold, Node, Surface, mix, step};
use super::figure::{SIDES, Slice, Trunk};
use super::material::{Material, RUBBER, STEEL, Slot, Weave, shade};
use super::{Detail, Maker, Style};
use crate::character::look::Part;
use crate::character::skeleton::Bone;
use glam::{Quat, Vec3};
use std::f32::consts::PI;

struct Cut {
    /// Heights of the buckles on the shell and on the cuff, over the ski base.
    shell: &'static [f32],
    cuff: &'static [f32],
    /// Height of the cuff.
    top: f32,
    /// A separate tongue down the front.
    tongue: bool,
    /// Rubber sole for walking.
    tread: bool,
}

const RACE: Cut = Cut {
    shell: &[0.098, 0.138],
    cuff: &[0.222, 0.275],
    top: 0.345,
    tongue: false,
    tread: false,
};
const FREESTYLE: Cut = Cut {
    shell: &[0.125],
    cuff: &[0.195, 0.290],
    top: 0.350,
    tongue: true,
    tread: false,
};
const TOURING: Cut = Cut {
    shell: &[0.110],
    cuff: &[0.245],
    top: 0.315,
    tongue: true,
    tread: true,
};

pub(super) const STYLES: &[Style] = &[
    Style {
        name: "Overlap",
        make: |m| make(m, &RACE),
    },
    Style {
        name: "Three-piece",
        make: |m| make(m, &FREESTYLE),
    },
    Style {
        name: "Touring",
        make: |m| make(m, &TOURING),
    },
];

/// Height of the sole over the ski base, m.
const SOLE: f32 = 0.040;

fn trunk<const N: usize>(rows: [(f32, f32, f32, f32, f32, f32); N]) -> Trunk {
    let slice = |(y, z, side, front, back, square)| Slice {
        y,
        z,
        side,
        front,
        back,
        square,
    };
    Trunk(rows.map(slice).to_vec())
}

fn make(m: &mut Maker<'_>, cut: &Cut) {
    let [shell, cuff, buckle] = m.choice(Part::Boots).dyes.map(|d| d.linear());
    m.paint(
        Slot::BootShell,
        Material::new([shell, RUBBER, cuff], Weave::Smooth).gloss(0.42),
    );
    m.paint(
        Slot::BootCuff,
        Material::new([cuff, RUBBER, shell], Weave::Smooth).gloss(0.42),
    );
    m.paint(
        Slot::Buckle,
        Material::new([buckle, shade(STEEL, 0.6), RUBBER], Weave::Smooth)
            .gloss(0.58)
            .metal(0.6),
    );
    let mut s = Surface::default();
    // Rigid molded alpine boot chassis with prominent ISO sole flange, toe/heel
    // binding welts, squared toe box, and solid heel counter.
    #[rustfmt::skip]
    let shell = trunk([
        // y      z      side   front  back   square
        (0.040, 0.000, 0.0510, 0.210, 0.120, 0.38),
        (0.055, 0.000, 0.0535, 0.213, 0.123, 0.40),
        (0.060, 0.000, 0.0500, 0.200, 0.112, 0.48),
        (0.086, 0.000, 0.0555, 0.197, 0.111, 0.56),
        (0.108, 0.000, 0.0550, 0.176, 0.106, 0.66),
        (0.130, 0.000, 0.0525, 0.136, 0.096, 0.76),
        (0.152, 0.000, 0.0505, 0.102, 0.088, 0.84),
        (0.180, 0.000, 0.0490, 0.083, 0.080, 0.88),
        (0.215, 0.000, 0.0480, 0.072, 0.072, 0.90),
    ]);
    let top = cut.top;
    #[rustfmt::skip]
    let cuff = trunk([
        (0.118, -0.004, 0.0575, 0.084, 0.095, 0.82),
        (0.150, -0.004, 0.0605, 0.098, 0.094, 0.84),
        (0.200, -0.002, 0.0600, 0.088, 0.088, 0.86),
        (0.270,  0.000, 0.0615, 0.082, 0.083, 0.88),
        (top - 0.012, 0.002, 0.0645, 0.081, 0.084, 0.90),
        (top,  0.002, 0.0650, 0.082, 0.086, 0.90),
    ]);

    for (side, out) in SIDES.into_iter().enumerate() {
        let foot = [Bone::BootL, Bone::BootR][side];
        let bind = m.skeleton.bind[foot.idx()].p.as_vec3();
        // Feet turn a trace outward at the toes.
        let place = |p: Vec3| {
            let toe = out * 0.004 * step(0.05, 0.2, p.z);
            Vec3::new(bind.x + p.x + toe, p.y, bind.z + p.z)
        };
        let on = Hold::one(foot);
        let (rows, cols) = (m.n(21), m.n(32));
        let grid = s.tube(rows, cols, |r, a| {
            let v = r as f32 / (rows - 1) as f32;
            let y = mix(SOLE, 0.215, v.powf(1.25));
            let mut p = shell.at(y).at(a);
            // Squared alpine toe-box and distinct sole welt step, not a pointy dress shoe.
            p.x *= 1. - 0.14 * step(0.14, 0.21, p.z) - 0.10 * step(0.01, -0.09, p.z);
            // Molded shell overlap dam down the instep and rigid heel spur behind.
            let seam = p.x * out + 0.30 * (p.z - 0.02);
            let front = p.z >= 0. && y >= 0.085;
            let lap = step(-0.004, 0.004, seam) * step(0.082, 0.102, y) * step(0., 0.03, p.z);
            let heel_spur = step(0.024, 0.010, p.x.abs())
                * step(-0.07, -0.10, p.z)
                * step(0.06, 0.09, y)
                * step(0.15, 0.12, y);
            p += Vec3::new(a.sin(), 0., a.cos()) * (0.005 * lap + 0.0045 * heel_spur);
            let sole = 0.058 + if cut.tread { 0.009 } else { 0. };
            Node::new(place(p), Slot::BootShell, on)
                .cloth(a * 0.08, y)
                .panels(sole - y, 0.0025 - (y - 0.066).abs())
                .seam(if front { seam.abs() } else { 0.2 })
                .open(mix(0.55, 1., step(SOLE, 0.09, y)))
                .snow(mix(0.9, 0.45, step(0.05, 0.12, y)))
        });
        let sole: Vec<_> = grid.row(0).take(cols).collect();
        s.cap(&sole, Vec3::NEG_Y, 0.);

        // Cuff, cut out in front where the foot bends.
        let (rows, cols) = (m.n(14), m.n(28));
        let edge = |a: f32| {
            let front = step(0.55, 0.95, a.cos());
            0.122 + 0.050 * front + 0.012 * step(0.6, 1., -a.cos())
        };
        let lid = |a: f32| top - 0.030 * a.cos().max(0.).powi(2) + 0.018 * (-a.cos()).max(0.);
        let grid = s.tube(rows, cols, |r, a| {
            let v = r as f32 / (rows - 1) as f32;
            let y = mix(edge(a), lid(a), v);
            let mut p = cuff.at(y).at(a);
            let seam = p.x * out + 0.010;
            let lap = 0.004 * step(-0.004, 0.004, seam) * step(0.02, 0.05, p.z);
            // A rib down the spine.
            let spine = 0.004 * step(0.018, 0.012, p.x.abs()) * step(-0.03, -0.06, p.z);
            p += Vec3::new(a.sin(), 0., a.cos()) * (lap + spine);
            let p = place(p);
            Node::new(p, Slot::BootCuff, m.fig.cuff_hold(p, side))
                .cloth(a * 0.07, y)
                .panels(-0.2, 0.0035 - (v - 0.06).abs() * 0.1)
                .seam(if a.cos() < 0. { 0.2 } else { seam.abs() })
                .snow(0.4)
        });
        let rim: Vec<_> = grid.row(rows - 1).collect();
        s.lip(&rim, Vec3::NEG_Y, 0.03, 0.005, Slot::BootCuff);
        let low: Vec<_> = grid.row(0).collect();
        s.lip(&low, Vec3::Y, 0.02, 0.004, Slot::BootCuff);
        // The liner looks out at the top.
        let (rows, cols) = (4, m.n(18));
        let grid = s.tube(rows, cols, |r, a| {
            let v = r as f32 / (rows - 1) as f32;
            let slice = cuff.at(top - 0.02).grown(-0.007 - 0.004 * step(0.8, 1., v));
            let mut p = slice.at(a);
            p.y = mix(top - 0.05, lid(a) + 0.030, v);
            let p = place(p);
            Node::new(p, Slot::BootCuff, m.fig.cuff_hold(p, side))
                .panels(0.2, -0.2)
                .snow(0.3)
        });
        let rim: Vec<_> = grid.row(rows - 1).collect();
        s.lip(&rim, Vec3::NEG_Y, 0.04, 0.008, Slot::BootCuff);

        if m.detail == Detail::Far {
            continue;
        }
        if cut.tongue {
            let (rows, cols) = (m.n(12), m.n(9));
            s.sheet(rows, cols, Vec3::Z, |r, c| {
                let v = r as f32 / (rows - 1) as f32;
                let u = c as f32 / (cols - 1) as f32 * 2. - 1.;
                let y = mix(0.112, top + 0.012, v);
                let a = u * mix(0.42, 0.62, v);
                let bend = step(0.13, 0.20, y);
                let base = shell.at(y).at(a).lerp(cuff.at(y).at(a), bend);
                let lift = 0.0075 * (1. - u.abs().powi(4)) - 0.001;
                let rib = 0.0014 * step(0.4, 0.8, (y * 330.).sin()) * step(0.17, 0.14, y);
                let p = place(base + Vec3::new(a.sin(), 0.15, a.cos()) * (lift + rib));
                Node::new(p, Slot::BootShell, on.mix(m.fig.cuff_hold(p, side), bend))
                    .panels(-0.2, 0.004 - (1. - u.abs()) * 0.03)
                    .snow(0.6)
            });
        }
        for (heights, piece, lean) in [(cut.shell, &shell, 0.35), (cut.cuff, &cuff, 0.12)] {
            for &y in heights {
                buckle_at(m, &mut s, (piece, y, lean), &place, side);
            }
        }
        // Power strap.
        let n = m.n(19);
        let slice = cuff.at(top);
        let path: Vec<_> = (0..n)
            .map(|i| {
                let a = (i as f32 / (n - 1) as f32 * 2. - 1.) * PI * 0.98;
                let mut p = slice.at(a) + slice.out(a) * 0.0005;
                p.y = lid(a) + 0.006;
                (place(p), slice.out(a))
            })
            .collect();
        let holds: Vec<_> = path.iter().map(|p| m.fig.cuff_hold(p.0, side)).collect();
        s.strap(
            &path,
            |_| 0.034,
            0.0035,
            |r| {
                Node::new(Vec3::ZERO, Slot::BootCuff, holds[r])
                    .panels(0.2, -0.2)
                    .snow(0.4)
            },
        );
    }
    m.add(&s);
}

/// A strap across the front with a lever on the outside. It lies on `piece`
/// at a height and climbs toward the shin by `lean`.
fn buckle_at(
    m: &Maker<'_>,
    s: &mut Surface,
    (piece, y, lean): (&Trunk, f32, f32),
    place: &impl Fn(Vec3) -> Vec3,
    side: usize,
) {
    const LIFT: f32 = 0.006;
    let out = SIDES[side];
    let foot = Hold::one([Bone::BootL, Bone::BootR][side]);
    let hold = |p: Vec3| {
        if p.y < 0.16 {
            foot
        } else {
            m.fig.cuff_hold(p, side)
        }
    };
    let at = |a: f32, lift: f32| {
        let slice = piece.at(y + lean * 0.05 * (a.cos() - 0.5));
        let mut p = slice.at(a) + slice.out(a) * lift;
        if p.y < 0.13 {
            p.x *= 1. - 0.24 * step(0.12, 0.20, p.z);
        }
        (place(p), slice.out(a))
    };
    let n = m.n(11);
    let path: Vec<_> = (0..n)
        .map(|i| at(out * mix(-1.05, 1.25, i as f32 / (n - 1) as f32), LIFT))
        .collect();
    let holds: Vec<_> = path.iter().map(|p| hold(p.0)).collect();
    s.strap(
        &path,
        |_| 0.016,
        0.003,
        |r| Node::new(Vec3::ZERO, Slot::Buckle, holds[r]).snow(0.4),
    );
    if !m.small() {
        return;
    }
    let path: Vec<_> = (0..6)
        .map(|i| {
            let t = i as f32 / 5.;
            at(out * mix(0.55, 1.45, t), LIFT + 0.0065 + 0.002 * t)
        })
        .collect();
    let on = hold(path[2].0);
    s.strap(
        &path,
        |t| mix(0.019, 0.013, t),
        0.005,
        |_| Node::new(Vec3::ZERO, Slot::Buckle, on).snow(0.2),
    );
    // Ladder on the inside.
    for k in 0..3 {
        let (p, o) = at(out * (-0.55 - 0.16 * k as f32), LIFT + 0.003);
        s.lump(
            p,
            Quat::from_rotation_arc(Vec3::Z, o),
            Vec3::new(0.0022, 0.0075, 0.0025),
            0.5,
            [4, 6],
            |_| Node::new(Vec3::ZERO, Slot::Buckle, hold(p)).panels(0.2, -0.2),
        );
    }
}
