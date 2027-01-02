//! The east-facing bench below Big Air. The main lanes start on
//! different grades and come together twice before the landing apron.
use super::{BUILT, CLEAR, GROOM, Grid, TRAIL, curve, ease, lerp, noise};
use crate::{Lip, Mountain};

fn practice(x: f64) -> f64 {
    // A single strip across both tracks of the short chair, with level ends.
    curve(
        &[
            (50., 2659.8),
            (140., 2659.8),
            (180., 2657.),
            (490., 2636.23),
            (535., 2634.4),
            (605., 2634.4),
        ],
        x,
        false,
    )
}

fn base(x: f64, z: f64, lanes: [f64; 4]) -> f64 {
    let d = x - 180.;
    let share =
        ease(340., 420., x) * ease(540., 470., x) + ease(620., 697., x) * ease(806., 742., x);
    let common = 2685. - 0.14 * d;
    let beds = [
        practice(x),
        lerp(2678. - 0.117 * d, common, share.max(ease(620., 697., x))),
        lerp(2689. - 0.153 * d, common, share),
        2706. - 0.192 * d,
    ];
    let mut y = beds[0];
    for j in 1..4 {
        let a = lanes[j - 1];
        let b = lanes[j];
        let mid = 0.5 * (a + b);
        let span = (b - a).max(0.);
        let room = (span * 0.32).min(22.);
        let blend = ease(a + room, (b - room).max(a + room + 0.01), z);
        let bank = ease(18., 2., (z - mid).abs()) * ease(34., 65., span);
        let gap = if j == 2 { 1. - share } else { 1. };
        y = lerp(y, beds[j], blend) + bank * gap * (3. + 2. * noise(9182, x / 82., z / 52.));
    }
    // A wide snow strip carries the north pair together. Large has
    // its own arch on the far side of the lift.
    let apron = 2568. - 0.07 * (x - 1002.) - 10. * ease(2410., 2490., z);
    lerp(y, apron, ease(805., 990., x))
}

fn pad(x: f64, z: f64, cx: f64, cz: f64) -> f64 {
    ease(48., 14., (x - cx).abs()) * ease(25., 12., (z - cz).abs())
}

pub(super) fn build(land: &mut Grid, m: &Mountain, first: usize) {
    let drops = &m.drops[first..first + 4];
    let paths: [Vec<_>; 4] = std::array::from_fn(|i| {
        std::iter::once(drops[i].at)
            .chain(drops[i].line.iter().copied())
            .collect()
    });
    let jumps: Vec<_> = m
        .jumps()
        .iter()
        .filter(|j| (first..first + 4).contains(&j.line))
        .map(|j| (j, m.lip(j)))
        .collect();
    for i in 0..=573 {
        let x = (2 * i) as f64;
        let lanes = paths.each_ref().map(|path| curve(path, x, false));
        for j in 1060..=1332 {
            let z = (2 * j) as f64;
            // Pry bends close to the uphill corner of the apron. Keep
            // the edge back until the two descents diverge.
            let turn = ease(2170., 2460., z);
            let edge = 1000. + 110. * turn;
            let w = ease(2120., 2192., z)
                * ease(2664., 2572., z)
                * ease(edge, edge - 96. + 36. * turn, x);
            let mut y = base(x, z, lanes);
            for &(q, ((cx, cz), (dx, dz))) in &jumps {
                let run = (x - cx) * dx + (z - cz) * dz;
                if !(-40. ..70.).contains(&run) {
                    continue;
                }
                let side = (z - cz) * dx - (x - cx) * dz;
                if side.abs() > 32. {
                    continue;
                }
                // Keep the whole cubic interpolation stencil level across
                // the marked deck. The side cuts start beyond the flags.
                let edge = (q.width * 0.5).ceil() * 2. + 2.;
                let deck = ease(edge + 4., edge, side.abs());
                let grade = base(x, cz, lanes);
                let mut deck_height = grade + q.rise(run);
                if q.lip == Lip::Boot {
                    deck_height += 1.55 * ease(1., 14., run) * ease(62., 15., run);
                }
                let face = ease(-q.ramp, 0., run) * ease(20., 2., run);
                let blend = ease(-q.ramp - 8., -q.ramp, run) * ease(64., 35., run);
                let hip = q.lip == Lip::Hip && side > 0.;
                if hip {
                    // The other takeoff sits on the skier's right, rising
                    // out of the landing bank beyond the level platform.
                    let crest = 16. + 0.15 * run;
                    let bank = ease(12., 3., (side - crest).abs());
                    let diagonal = run - 0.26 * (side - 16.);
                    let lift = 1.6 * ease(-33., 0., run) * ease(44., 3., run) + q.rise(diagonal);
                    y = lerp(y, grade + lift, bank * blend);
                } else {
                    y -= q.height * face * ease(22., edge + 3., side.abs());
                }
                y = lerp(y, deck_height, deck * blend);
            }
            // The long rail spans a dip. Leave the skier's right open.
            y -= 1.9 * ease(453., 473., x) * ease(496., 477., x) * ease(13., 5., (z - 2496.).abs());
            // Low side hits outside the straight approach to each lip.
            for (cx, cz) in [
                (350., 2323.),
                (571., 2390.),
                (739., 2320.),
                (385., 2531.),
                (670., 2460.),
                (834., 2530.),
            ] {
                y += 1.4
                    * ease(cx - 16., cx, x)
                    * ease(cx + 9., cx, x)
                    * ease(8., 3., (z - cz).abs());
            }
            y = lerp(y, 2692., pad(x, z, 160., 2438.));
            y = lerp(y, 2560., pad(x, z, 1030., 2470.));
            let h = &mut land.h[j * land.n + i];
            *h = lerp(f64::from(*h), y, w) as f32;
            if i % 2 == 0 && j % 2 == 0 && w > 0.65 {
                let mask = &mut land.mask[j / 2 * land.m + i / 2];
                *mask |= GROOM | CLEAR | BUILT;
                if lanes
                    .iter()
                    .enumerate()
                    .any(|(k, &v)| (z - v).abs() < 18. && (k != 0 || x <= 522.))
                {
                    *mask |= TRAIL;
                }
            }
        }
    }
}

impl crate::World {
    /// Feet along the outside of the first bank, shared by the mesh
    /// and the barrier. The first and last panels guard both shoulders.
    pub fn switchyard_fence(&self) -> [glam::DVec3; 33] {
        use firn_sim::{
            math::{cos, sin},
            terrain::Terrain,
        };
        std::array::from_fn(|i| {
            let angle = 0.29 + i as f64 * 0.042;
            let x = 506. - 112. * cos(angle);
            let z = 2070. + 112. * sin(angle);
            glam::DVec3::new(x, self.height(x, z), z)
        })
    }

    pub(crate) fn guard_switchyard(&self, mut add: impl FnMut(firn_sim::terrain::Contact)) {
        use firn_sim::terrain::{Contact, ContactKind};
        use glam::DVec3;
        if self.mountain().id != "horseshoe" {
            return;
        }
        for &[a, b] in self.switchyard_fence().array_windows() {
            // Overlapping cables form a continuous net down into the
            // snow. Barrier is shared by the skier and the fallen body.
            for j in -2..=8 {
                let lift = DVec3::Y * (0.45 * f64::from(j));
                add(Contact {
                    axis: [a + lift, b + lift],
                    radius: 0.26,
                    kind: ContactKind::Barrier,
                });
            }
        }
    }
}
