//! Links between the western lifts. The map and terrain share the survey.
use super::Mountainside;
use crate::generate::{BUILT, CLEAR, GROOM, TRAIL, curve};
use firn_sim::math::{atan2, hypot, lerp, smoothstep as ease};

pub(crate) const CROWBAR: &[(f64, f64)] = &[
    (512., 1118.),
    (519., 1109.),
    (526., 1100.),
    (523., 1092.),
    (513.9, 1087.8),
    (508.7, 1084.6),
    (505.3, 1080.7),
    (502.1, 1076.3),
    (498.8, 1071.1),
    (494.3, 1066.2),
    (488.6, 1062.1),
    (482.0, 1058.9),
    (474.8, 1058.6),
    (467.8, 1060.3),
    (461.1, 1063.0),
    (455.0, 1066.8),
    (449.5, 1071.5),
    (444.8, 1077.0),
    (441.0, 1083.1),
    (438.3, 1089.8),
    (436.6, 1096.8),
    (436.0, 1104.0),
];

// Cut inside the wind hut, then follow the ridge round to the run-in.
// The station bench and the snow from the Big Air gate down are fixed.
pub(super) fn connect(side: &mut Mountainside) {
    let (n, m) = (side.n(), side.m());
    for z in (1024..=1148).step_by(2) {
        for x in (396..=556).step_by(2) {
            let (dx, dz) = (x as f64 - 482., 1104. - z as f64);
            let t = atan2(dz.max(0.), dx);
            let s = 46. * t;
            let inside = 13. * (t / 0.6).min(1.) * ((1.62 - t) / 0.75).clamp(0., 1.);
            let off = hypot(dx, dz) - 46. + inside;
            let along = 0.778 * (dx - 46.) - 0.629 * dz;
            let entry = dz + 0.63 * (dx - 46.).max(0.);
            let w = ease(29., 10., off.abs())
                * ease(-1., 3., entry)
                * ease(21., 9., along)
                * ease(1116., 1104., z as f64)
                * ease(139., 116., s)
                * ease(8., 17., hypot(x as f64 - 527.4, z as f64 - 1071.))
                * ease(15., 28., hypot(x as f64 - 544., z as f64 - 1064.));
            let east = dx - 34.;
            let north = 14. + dz;
            let fork = ease(-18., -6., east)
                * ease(44., 23., east)
                * ease(-24., -6., north)
                * ease(32., 18., north);
            if w == 0. && fork == 0. {
                continue;
            }
            let hand = ease(25., 0., s);
            let bed = curve(
                &[
                    (0., 3170.4),
                    (16., 3164.),
                    (36., 3157.),
                    (65., 3142.),
                    (91., 3132.),
                    (119., 3120.),
                    (140., 3110.),
                ],
                s,
                false,
            );
            let bank = 0.05 * off.clamp(0., 14.).powi(2) * ease(0., 32., s) * ease(142., 118., s);
            let h = &mut side.ground[z / 2 * n + x / 2];
            let lane = lerp(
                f64::from(*h),
                bed + bank - hand * (0.46 - 0.085 * (dx - 46.).clamp(0., 10.)),
                w,
            );
            // Start above the junction with two separate fall lines.
            let apron = 3175. + 0.05 * north * ease(-16., -4., north) * ease(5., 1., north)
                - 0.21 * east
                - 0.006 * east.max(0.).powi(2);
            let turn = 3174.4 - 0.17 * east.min(11.) - 0.014 * north.max(0.).powi(2)
                + 0.007 * (east - 11.).max(0.).powi(2);
            let split = lerp(apron, turn, ease(1.5, 10., north));
            *h = lerp(lane, split, fork) as f32;
            if x % 4 == 0 && z % 4 == 0 && w.max(fork) > 0.14 {
                side.mask[z / 4 * m + x / 4] |= BUILT | GROOM | CLEAR | TRAIL;
            }
        }
    }
}
