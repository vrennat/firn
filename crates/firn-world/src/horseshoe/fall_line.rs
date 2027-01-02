//! The two racing rolls on the west face. Distances here start at the wand,
//! four metres below the hut, and are measured in plan like the gates.
use super::Mountainside;
use crate::generate::{BUILT, CLEAR, GROOM, TRAIL, curve, noise};
use firn_sim::math::{lerp, smoothstep as ease, tan};

const FINISH: usize = 1040;
const AXIS: (f64, f64) = (0.45399049973954675, 0.8910065241883679);
// Along-course pitch in degrees. Short convex transitions at 211 and
// 642 m lead straight into the two steepest landing pitches.
const PITCH: &[(f64, f64)] = &[
    (0., 27.),
    (70., 20.),
    (120., 19.),
    (158., 22.),
    (190., 15.),
    (201., 16.25),
    (210., 16.25),
    (213., 29.2),
    (227., 29.2),
    (251., 21.),
    (271., 20.),
    (307., 24.),
    (317., 24.),
    (365., 34.),
    (397., 29.),
    (443., 22.),
    (493., 26.),
    (517., 26.),
    (536., 20.),
    (560., 13.),
    (578., 13.),
    (612., 20.),
    (640., 21.5),
    (642., 21.5),
    (644., 34.),
    (659., 34.),
    (686., 26.),
    (732., 26.),
    (751., 23.),
    (768., 19.),
    (799., 22.),
    (817., 24.),
    (856., 12.),
    (902., 8.),
    (949., 9.),
    (1002., 13.),
    (1040., 11.),
];
// Metres of rise per metre to skier's left, following the natural shoulder.
const CAMBER: &[(f64, f64)] = &[
    (0., 0.1),
    (100., 0.13),
    (210., 0.16),
    (267., 0.17),
    (342., 0.04),
    (390., 0.04),
    (440., 0.02),
    (492., -0.05),
    (560., -0.16),
    (600., -0.16),
    (629., -0.12),
    (713., -0.12),
    (752., -0.03),
    (775., 0.06),
    (830., -0.06),
    (930., 0.),
];

fn sample(knots: &[(f64, f64)], d: f64) -> f64 {
    let i = knots
        .partition_point(|&(at, _)| at < d)
        .clamp(1, knots.len() - 1);
    let (a, lo) = knots[i - 1];
    let (b, hi) = knots[i];
    lerp(lo, hi, ((d - a) / (b - a)).clamp(0., 1.))
}

fn section() -> [(f64, f64); FINISH + 1] {
    let mut y = 2231.5;
    std::array::from_fn(|i| {
        let d = i as f64;
        // Spread the remaining fall across the runouts below the rolls
        // to meet the next shoulder without a step.
        let bed = y - 4.104295537 * ease(268., 346., d) - 7.999621176 * ease(707., 900., d);
        y -= tan(sample(PITCH, d + 0.5).to_radians());
        (bed, sample(CAMBER, d))
    })
}

pub(super) fn shape(side: &mut Mountainside) {
    let (n, m) = (side.n(), side.m());
    // Keep both sides of the chair out of the trees, including the
    // overhead return across the dip where the rope reverses grade.
    for j in (3692..=4832).step_by(4) {
        let mid = 922. + (j as f64 - 3704.) * 1018. / 1116.;
        for i in (mid as usize / 4 - 4)..=(mid as usize / 4 + 4) {
            side.mask[j / 4 * m + i] |= CLEAR;
        }
    }
    let profile = section();
    let (u, v) = AXIS;
    for j in (3680..=4840).step_by(2) {
        for i in (780..=1480).step_by(2) {
            let x = i as f64 - 864.;
            let z = j as f64 - 3744.;
            let d = x * u + z * v;
            let r = x * v - z * u;
            if r.abs() > 54. || !(-26.0..=1180.).contains(&d) {
                continue;
            }
            let k = (d as usize).min(FINISH - 1);
            let (a, b) = profile[k];
            let (c, e) = profile[k + 1];
            let t = d - k as f64;
            let h = if d > FINISH as f64 {
                profile[FINISH].0 - 0.16 * (d - FINISH as f64)
            } else {
                lerp(a, c, t) + r * lerp(b, e, t)
            };
            // Ease the chair exit down to the back of the hut. Keep the
            // entire race section, including the launch, on its own grade.
            let path =
                ease(0., 12., r) * ease(54., 46., r) * ease(-26., -16., d) * ease(-6., -10., d);
            let h = lerp(h, 2238.1 + 0.073 * r - 0.05 * (d + 10.), path);
            let w = ease(-26., -6., d) * ease(1180., 1104., d) * ease(54., 29., r.abs());
            let w = w.max(path);
            let y = &mut side.ground[(j / 2) * n + i / 2];
            *y = lerp(f64::from(*y), h, w) as f32;
            if i % 4 == 0 && j % 4 == 0 && r.abs() <= 34. {
                let mask = &mut side.mask[j / 4 * m + i / 4];
                *mask |= GROOM | CLEAR | TRAIL;
                if (d - 211.).abs() < 24. || (d - 642.).abs() < 24. {
                    *mask |= BUILT;
                }
            }
        }
    }

    bowl(side, profile[FINISH].0);

    // Cross the glacial sill below Shore Pine. The lake survey reaches
    // past this little ridge, so finish the ski cut after the basin.
    for j in (4380..=4610).step_by(2) {
        let z = j as f64;
        let mid = 1840. + (z - 4360.) * 34. / 152.;
        let grade = curve(
            &[
                (4380., 1799.8),
                (4420., 1796.),
                (4484., 1789.),
                (4512., 1784.),
                (4570., 1766.),
                (4610., 1759.),
            ],
            z,
            false,
        );
        for i in (1810..=1930).step_by(2) {
            let r = i as f64 - mid;
            let w = ease(4380., 4420., z) * ease(4610., 4550., z) * ease(24., 10., r.abs());
            let y = &mut side.ground[j / 2 * n + i / 2];
            *y = lerp(f64::from(*y), grade + 0.004 * r * r, w) as f32;
        }
    }
}

// The outside of the bend climbs back up the divide. Keep the fall line
// open all the way up the counter-slope, with the chair trail peeling
// left through the low side of the bowl after the nets end.
fn bowl(side: &mut Mountainside, clock: f64) {
    let (n, m) = (side.n(), side.m());
    let (u, v) = AXIS;
    for j in (4290..=5270).step_by(2) {
        for i in (1040..=1810).step_by(2) {
            let x = i as f64 - 864.;
            let z = j as f64 - 3744.;
            let d = x * u + z * v;
            let r = x * v - z * u;
            if !(790.0..=1540.).contains(&d) || !(-240.0..=215.).contains(&r) {
                continue;
            }
            let t = (d - 1040.).max(0.);
            let grain = |size| noise(396, x / size, z / size);
            let spur = grain(65.) * 21. + grain(22.) * 9. + grain(9.) * 4.;
            let mouth = ease(910., 1150., d);
            let crest = ease(1280., 1480., d);
            let wall = mouth * (1. - 0.65 * crest);
            let exit = ease(1170., 1230., d) * ease(1325., 1245., d) * ease(0., 90., r);
            let rise = (d - 1210.).max(0.);
            // Round the transition from the eleven-degree finish pitch
            // into the shallow floor. The far bank gathers speed gradually
            // in reverse, without an abrupt break under the skis.
            let grade = t.min(62.);
            let coast = clock - 0.04 * t - 0.153 * grade * (1. - grade / 124.);
            let bank = 0.00162 * rise * rise * ease(168., 48., r);
            // Drain only the outlet into the chair trail. Higher up, wrap
            // the bank back towards the bowl on both sides so a skier
            // losing speed cannot slide out across the steep left flank.
            let wrap = ease(1250., 1340., d);
            let drain =
                0.149 * (r - 8.).max(0.) * ease(0., 48., r) * ease(1110., 1210., d) * (1. - wrap);
            let across = r.abs().min(56.);
            let cradle = 0.022 * across * across / (1. + 0.0009 * across * across)
                * wrap
                * ease(122., 56., r.abs());
            let wing = ((-r).max(r * (1. - ease(1090., 1210., d))) - 18.).max(0.);
            let relief = 0.00155 * wing * wing * (1. + 0.33 * grain(63.));
            let rim = 54. + 83. * wall + 0.65 * spur;
            let bed = &mut side.ground[j / 2 * n + i / 2];
            let old = f64::from(*bed);
            let h = coast + bank - drain + relief + cradle;
            let coverage = ease(rim + 72., rim - 16., r.abs()).max(exit);
            // Let two spurs reach into the upper margin without changing
            // the grade under a straight run from the clock.
            let finger = 23. * grain(42.) + 10. * grain(19.) + 0.25 * r.clamp(-70., 70.);
            let shoulder_end = 1436. + finger;
            let w = ease(1540., shoulder_end, d) * ease(213., 146., r) * coverage;
            let new = lerp(old, h, ease(1040., 1064., d))
                + ease(954., 1070., d) * ease(1064., 1040., d) * relief;
            *bed = lerp(old, new, w) as f32;
            if i % 4 != 0 || j % 4 != 0 {
                continue;
            }
            // Stagger the two stands. Tongues of untracked snow reach
            // past the groomed margin between the fingers of trees.
            let shoulder = ease(790., 1010., d) * ease(1530., 1440., d);
            let taper = ease(1190., 1390., d);
            let edge = 34. + shoulder * (8. + 49. * wall + 1.5 * spur - 37. * taper);
            let gap = 75. * ease(1180., 1230., d) * ease(1270., 1230., d) * ease(40., 100., r);
            let mask = &mut side.mask[j / 4 * m + i / 4];
            // Keep a groomed strip right up the bank for a straight tuck.
            // On either side let the forest close in between the spurs.
            let tip = 1406. + 1.5 * finger + 0.8 * spur - 0.6 * r.abs();
            let clear = lerp(36., 16., ease(1270., 1360., d)) + 49. * wall * (1. - taper);
            let opening = edge.max(clear) + gap;
            let brake = r.abs() < lerp(67., 12., ease(1230., 1350., d)) && d < 1385.;
            if r.abs() < opening && (d < tip || brake) {
                *mask |= CLEAR;
                if r.abs() < edge + gap - 4. && d < tip - 12. {
                    *mask |= TRAIL;
                }
                if brake && r.abs() < 29. + 38. * wall {
                    *mask |= GROOM;
                }
            }
        }
    }
}

// Small stands on the sheltered slopes frame the low outlet. Fade them out
// on steep rock and leave the full braking lane and the chair cut open.
pub(super) fn groves(side: &Mountainside, land: &mut [crate::Land]) {
    let (u, v) = AXIS;
    for j in 1100..1290 {
        for i in 285..430 {
            let k = j * side.m() + i;
            if side.mask[k] & CLEAR != 0 {
                continue;
            }
            let x = (4 * i) as f64 - 864.;
            let z = (4 * j) as f64 - 3744.;
            let d = x * u + z * v;
            let r = x * v - z * u;
            let tree = &mut land[k];
            let band = ease(930., 1050., d)
                * ease(1490., 1320., d)
                * ease(177., 109., r.abs())
                * ease(0.68, 0.35, tree.slope as f64);
            let stand = noise(782, x / 47., z / 36.) + 0.42 * noise(486, x / 15., z / 17.);
            let fill = 0.55 * band * ease(-0.58, 0.26, stand);
            tree.tree_density = tree.tree_density.max(fill as f32);
        }
    }
}
