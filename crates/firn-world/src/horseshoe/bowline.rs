//! A single shoulder falling from the east gate of the Crown to East Dock.
use super::Mountainside;
use crate::generate::{CLEAR, GROOM, TRAIL, curve};
use firn_sim::math::{hypot, lerp, smoothstep as ease};

// Southing and elevation on the open face, from the Crown to East Dock.
const FALL: &[(f64, f64)] = &[
    (384., 3781.4),
    (476., 3668.),
    (528., 3618.),
    (640., 3537.),
    (890., 3365.),
    (1145., 3182.),
    (1450., 2986.),
    (1630., 2872.),
    (1780., 2780.),
    (1900., 2693.),
    (2020., 2599.),
    (2130., 2528.),
    (2240., 2472.),
    (2370., 2420.),
    (2490., 2374.),
    (2680., 2301.),
    (2850., 2242.),
    (3030., 2186.),
    (3150., 2172.),
    (3232., 2160.),
];

fn rib(x: f64, z: f64) -> f64 {
    // The long face is on the east side of the run. One exposed nose
    // gives way to a saddle, with a shorter crest behind it.
    let crest = curve(
        &[
            (500., 70.),
            (675., 105.),
            (800., 124.),
            (940., 117.),
            (1090., 70.),
            (1250., 118.),
            (1390., 85.),
            (1580., 108.),
        ],
        z,
        false,
    );
    let height = curve(
        &[
            (490., 0.),
            (630., 59.),
            (712., 151.),
            (775., 172.),
            (842., 249.),
            (918., 233.),
            (1000., 222.),
            (1120., 36.),
            (1250., 138.),
            (1330., 120.),
            (1430., 52.),
            (1570., 0.),
        ],
        z,
        false,
    );
    let u = x - crest;
    let foot = if u < 0. { (crest - 31.).max(28.) } else { 114. };
    let flank = (1. - u.abs() / foot).clamp(0., 1.);
    // A windward back broad enough to survive the distant grid.
    let shoulder = curve(
        &[
            (620., 0.19),
            (780., 0.48),
            (872., 0.44),
            (990., 0.52),
            (1130., 0.23),
        ],
        z,
        false,
    );
    let cap = if u < 0. { shoulder * 0.84 } else { shoulder };
    let back = flank * ease(0., 0.35, flank);
    let peak = height
        * lerp(
            back,
            1. - 0.28 * (1. - flank).powi(2),
            ease(1. - cap - 0.19, 1. - cap + 0.07, flank),
        );
    let toe =
        ease(1560., 1785., z) * ease(2100., 1850., z) * ease(34., 52., x) * ease(115., 62., x);
    let shoulder = |a: f64, b: f64, c: f64| {
        ease(0., 1., (1. - ((z - a) / b).abs()).max(0.))
            * ease(31., 48., x)
            * ease(105., 65., x)
            * c
    };
    let step = shoulder(701., 92., 53.) + shoulder(839., 94., 75.) + shoulder(979., 76., 49.);
    let groove = |a: f64, b: f64| {
        ease(b, 0., (z - a + 0.7 * (x - 72.)).abs()) * ease(40., 65., x) * ease(106., 80., x)
    };
    let cut = 0.32 * groove(766., 49.) + 0.47 * groove(916., 42.);
    (peak.max(step) + 21. * toe) * (1. - cut)
}

pub(super) fn shape(side: &mut Mountainside) {
    lake_face(side);
    approach(side);
    chute(side);
    fork(side);
    anchor_bank(side);
}

// At the outside of the turn the rib sheds snow towards Anchor.
// Match the run's crossfall at the toe, then steepen to meet the rock.
fn anchor_bank(side: &mut Mountainside) {
    let n = side.n();
    let anchor = &side.mountain.drops[4].line;
    for j in (690..=1060).step_by(2) {
        let z = j as f64;
        let centre = curve(anchor, z, true);
        let start = j / 2 * n;
        let i = (centre * 0.5) as usize;
        let floor = lerp(
            f64::from(side.ground[start + i]),
            f64::from(side.ground[start + i + 1]),
            centre * 0.5 - i as f64,
        );
        let slope = 0.12 + 0.16 * ease(880., 760., z);
        let fade = ease(690., 772., z) * ease(1060., 964., z);
        // The rock toe turns back across the fall line. Carry the apron
        // past it so the two slopes do not pinch off a hollow.
        let toe = 60. * ease(837., 893., z) * ease(1030., 956., z);
        for k in 1620..i + 6 {
            let x = (k * 2) as f64;
            let u = centre - x;
            let w = fade * ease(-12., 4., u) * ease(3240., 3300., x);
            let y = floor + slope * u + 0.0025 * u * u / (1. + u / 140.);
            let h = &mut side.ground[start + k];
            let bed = f64::from(*h);
            let shoulder = lerp(y, bed.max(y), ease(48. + toe, 100. + toe, u));
            *h = lerp(bed, shoulder, w) as f32;
        }
    }
}

fn approach(side: &mut Mountainside) {
    let (n, m) = (side.n(), side.m());
    // On the shared approach the longitudinal coordinate follows
    // the gate bearing. Unwind into the south-facing chute at the fork.
    for j in (362..=632).step_by(2) {
        for i in (2660..=3030).step_by(2) {
            let dx = i as f64 - 2688.;
            let dz = j as f64 - 384.;
            let s = 0.857493 * dx + 0.514496 * dz;
            let t = 0.857493 * dz - 0.514496 * dx;
            let span = 14. + ease(18., 119., s) * if t > 0. { 68. } else { 14. };
            let w = ease(-19., -6., s) * ease(382., 291., s) * ease(span + 25., span, t.abs());
            let h = &mut side.ground[j / 2 * n + i / 2];
            let fall = curve(
                &[
                    (-15., 3793.),
                    (0., 3781.4),
                    (14., 3767.5),
                    (50., 3728.7),
                    (75., 3705.),
                    (102., 3687.),
                    (140., 3671.),
                    (185., 3658.),
                    (230., 3644.),
                    (280., 3618.),
                    (380., 3551.),
                ],
                s,
                false,
            );
            *h = lerp(
                f64::from(*h),
                fall + 0.0008 * t * t - 0.36 * t * ease(50., 260., s),
                w,
            ) as f32;
            if i % 4 == 0 && j % 4 == 0 && s > 14. && s < 147. && t.abs() < 16. {
                side.mask[j / 4 * m + i / 4] |= GROOM;
            }
        }
    }
}

// The three runs share one falling shoulder. Ease Anchor and East Rim
// back onto their own grades past the blue flags without a reverse slope.
fn fork(side: &mut Mountainside) {
    let n = side.n();
    for i in (2940..=3290).step_by(2) {
        let x = i as f64;
        let dx = x - 2928.;
        let south = 528. + 0.255 * dx;
        let north = 528. - 0.275 * dx;
        let anchor = curve(
            &[
                (2940., 3614.),
                (2966., 3599.),
                (2996., 3582.),
                (3030., 3576.),
                (3080., 3566.),
                (3140., 3550.),
                (3190., 3531.),
            ],
            x,
            false,
        );
        let rim = curve(
            &[
                (2940., 3617.),
                (2966., 3608.),
                (3000., 3600.),
                (3080., 3583.),
                (3170., 3563.),
                (3260., 3538.),
            ],
            x,
            false,
        );
        for j in (390..=634).step_by(2) {
            let z = j as f64;
            let h = &mut side.ground[j / 2 * n + i / 2];
            let old = f64::from(*h);
            let arm = ease(north + 0.14 * dx, south - 0.14 * dx, z);
            let y = lerp(rim, anchor, arm);
            let w = ease(2940., 2962., x)
                * lerp(ease(3290., 3150., x), ease(3180., 3100., x), arm)
                * ease(north - 42., north - 16., z)
                * ease(south + 23., south + 6., z)
                * ease(3., 13., (x - 2688.) * 0.514496 - (z - 384.) * 0.857493);
            *h = lerp(old, old.min(y), w) as f32;
        }
    }
}

fn chute(side: &mut Mountainside) {
    let (n, m) = (side.n(), side.m());
    let line = &side.mountain.drops[3];
    let mut arc = Vec::from([line.at]);
    arc.extend_from_slice(&line.line);
    // Keep the neighbouring floors clear until the approaches join.
    let mut anchor = Vec::from([side.mountain.drops[4].at]);
    anchor.extend_from_slice(&side.mountain.drops[4].line);
    let mut rim = Vec::from([side.mountain.drops[5].at]);
    rim.extend_from_slice(&side.mountain.drops[5].line);
    for j in (510..=3232).step_by(2) {
        let z = j as f64;
        let centre = curve(&arc, z, true);
        let rise = curve(FALL, z, false);
        let dx = (curve(&arc, z + 8., true) - curve(&arc, z - 8., true)) / 16.;
        let dy = (curve(FALL, z + 8., false) - curve(FALL, z - 8., false)) / 16.;
        let along = dx * dy / (1. + dx * dx);
        let rope_x = (z - 350.) * 1004. / 2886. + 2740.;
        let bench = curve(
            &[
                (1390., 0.),
                (1510., -17.),
                (1620., 7.),
                (1720., -24.),
                (1910., 5.),
                (2000., 0.),
            ],
            z,
            false,
        );
        for i in (2720..=3990).step_by(2) {
            let x = i as f64;
            let u = x - centre;
            if !(-170. ..=225.).contains(&u) {
                continue;
            }
            let nearest = |p: &[(f64, f64)]| {
                p.windows(2)
                    .filter(|ab| z >= ab[0].1.min(ab[1].1) - 64. && z <= ab[1].1.max(ab[0].1) + 64.)
                    .map(|ab| {
                        let ((a, b), (c, d)) = (ab[0], ab[1]);
                        let t = (((x - a) * (c - a) + (z - b) * (d - b))
                            / ((c - a).powi(2) + (d - b).powi(2)))
                        .clamp(0., 1.);
                        hypot(x - lerp(a, c, t), z - lerp(b, d, t))
                    })
                    .fold(100., f64::min)
            };
            let guard = lerp(
                1.,
                ease(21., 60., nearest(&anchor)) * ease(26., 62., nearest(&rim)),
                ease(542., 605., z) * ease(3210., 3070., z),
            ) * ease(22., 45., x - rope_x);
            // East Rim passes behind the outside bank before both lines
            // arrive on the same apron. Leave its last traverse alone.
            let w = guard
                * lerp(1., ease(3830., 3800., x), ease(2860., 3020., z))
                * ease(510., 566., z)
                * ease(3232., 3190., z)
                * ease(-160., -58., u)
                * ease(222., 125., u);
            if w <= 0. {
                continue;
            }
            let valley = u / hypot(1., dx);
            let bank = ease(17., 38., valley.abs()) * ease(3220., 3175., z);
            let floor = rise
                + along * u
                + (0.003
                    + bank * 0.006
                    + 0.004 * ease(1660., 1850., z) * ease(2570., 2300., z)
                    + 0.003 * ease(2880., 3000., z) * ease(3210., 3160., z))
                    * valley
                    * valley
                    / (1. + (valley / 62.).powi(2));
            let close = ease(-34., -62., u) * ease(-165., -90., u);
            let target = floor + rib(u, z) + close * bench;
            let h = &mut side.ground[j / 2 * n + i / 2];
            *h = lerp(f64::from(*h), target, w) as f32;
            if i % 4 == 0 && j % 4 == 0 && valley.abs() < 41. && w > 0.2 {
                side.mask[j / 4 * m + i / 4] |= CLEAR | TRAIL;
            }
        }
    }
}

// From across the water the lower skyline passes in front of the lift.
// Leave the stopping shelf and the two traverses above the cut alone.
fn lake_face(side: &mut Mountainside) {
    let n = side.n();
    for j in (1730..=2250).step_by(2) {
        let z = j as f64;
        let channel = curve(
            &[
                (1740., 2740.),
                (1760., 2688.),
                (1790., 2651.),
                (1830., 2606.),
                (1870., 2562.),
                (1920., 2505.),
                (1960., 2455.),
                (2020., 2382.),
                (2100., 2188.),
                (2180., 1938.),
                (2250., 1850.),
            ],
            z,
            false,
        );
        let axis = curve(
            &[
                (1730., 2704.),
                (1830., 2682.),
                (1910., 2650.),
                (2010., 2604.),
                (2180., 2530.),
            ],
            z,
            false,
        );
        let span = curve(
            &[
                (1730., 28.),
                (1820., 58.),
                (1910., 115.),
                (2020., 162.),
                (2140., 182.),
            ],
            z,
            false,
        );
        let bend = curve(
            &[
                (1750., 4.),
                (1820., -10.),
                (1870., 6.),
                (1930., -14.),
                (2020., -3.),
            ],
            z,
            false,
        );
        for i in (2400..=2910).step_by(2) {
            let x = i as f64;
            let u = x - axis;
            let end = ease(1740., 1788., z) * ease(2210., 2070., z);
            let k = ease(1820., 2000., z);
            // Carry the western shoulder through the headwall so the
            // channel has a downhill outlet on both sides.
            let shoulder = if u < 0. {
                span + 43. * ease(1740., 1780., z) * ease(1940., 1850., z)
            } else {
                span
            };
            let w =
                end * ease(
                    shoulder * if u < 0. { 1.1 } else { 1.26 },
                    shoulder * 0.58,
                    u.abs(),
                ) * ease(2400., 2460., x);
            let wall = ease(1750., 1825., z) * ease(1990., 1880., z);
            let spine = ease(69., 0., (u - 51. - bend).abs());
            let hollow = ease(41., 0., (u - bend).abs());
            let bank = lerp(0.55, -0.61, k) * (hypot(u, 12.) - 12.) + 0.21 * u;
            let h = &mut side.ground[j / 2 * n + i / 2];
            let bed = f64::from(*h);
            let fan = channel + bank + wall * (spine * 76. - hollow * 19.)
                - 39. * ease(1740., 1785., z) * ease(2210., 2090., z)
                - 0.44 * u * ease(1880., 2010., z);
            *h = lerp(bed, lerp(fan, fan.max(bed), ease(1990., 2070., z)), w) as f32;
        }
    }
    for j in (1170..=2090).step_by(2) {
        let z = j as f64;
        let wire = 2740. + (z - 350.) * 1004. / 2886.;
        let w = ease(1170., 1370., z) * ease(2090., 1880., z);
        let apron = curve(
            &[
                (1170., 3090.),
                (1400., 2924.),
                (1590., 2865.),
                (1730., 2767.),
                (1840., 2751.),
                (1930., 2660.),
                (2090., 2535.),
            ],
            z,
            false,
        );
        for i in (2920..=3390).step_by(2) {
            let x = i as f64;
            let u = wire - x;
            let h = &mut side.ground[j / 2 * n + i / 2];
            let west = ease(102., 31., (u - 109. + (z - 1325.) * 0.24).abs());
            let east = ease(87., 24., (u - 172. + (z - 1650.) * 0.14).abs());
            let mix = ease(2920., 3000., x) * ease(27., 50., u) * ease(225., 178., u);
            let flank = apron + 0.27 * (u - 100.);
            *h = lerp(f64::from(*h), flank, mix * w * west.max(east)) as f32;
        }
    }
}
