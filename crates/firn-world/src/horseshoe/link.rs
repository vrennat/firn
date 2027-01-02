//! Three tangent bends from the Big Air arch to the second park crossing.
//! Measure stations in metres along the turns, and bank each outside edge.
use super::Mountainside;
use crate::generate::{BUILT, CLEAR, GROOM, TRAIL, curve};
use firn_sim::math::{atan2, hypot, lerp, smoothstep as ease};
use std::f64::consts::FRAC_PI_2;
pub(crate) const LINE: &[(f64, f64)] = &[
    (436., 2070.),
    (438., 2088.),
    (445., 2105.),
    (457., 2119.),
    (471., 2131.),
    (488., 2138.),
    (506., 2140.),
    (555., 2140.),
    (574., 2142.),
    (591., 2147.),
    (608., 2156.),
    (622., 2168.),
    (634., 2182.),
    (643., 2199.),
    (648., 2216.),
    (650., 2235.),
    (652., 2252.),
    (656., 2268.),
    (664., 2282.),
    (675., 2295.),
    (688., 2306.),
    (702., 2314.),
    (718., 2318.),
    (735., 2320.),
    (747., 2334.),
    (758., 2344.),
];
const A: f64 = 70. * FRAC_PI_2;
const B: f64 = A + 49.;
const C: f64 = B + 95. * FRAC_PI_2;
const END: f64 = C + 85. * FRAC_PI_2;

fn station(x: f64, z: f64) -> (f64, f64) {
    if x < 506. {
        let r = hypot(506. - x, z - 2070.);
        (70. * atan2(z - 2070., 506. - x), r - 70.)
    } else if x < 555. {
        (A + x - 506., z - 2140.)
    } else if z < 2235. {
        (
            B + 95. * atan2(x - 555., 2235. - z),
            95. - hypot(x - 555., 2235. - z),
        )
    } else if x < 735. {
        (
            C + 85. * atan2(z - 2235., 735. - x),
            hypot(z - 2235., 735. - x) - 85.,
        )
    } else {
        (END + x - 735., z - 2320.)
    }
}
pub(super) fn connect(side: &mut Mountainside) {
    let (n, m) = (side.n(), side.m());
    // Carry the landing shoulder round the inside of the bend. A
    // skier turning before the arch must find the bank, not a hollow.
    for z in (1920..=2200).step_by(2) {
        let row = z / 2 * n;
        let approach = f64::from(side.ground[row + 218]);
        let along = z as f64;
        let blend = ease(1920., 2020., along) * ease(2174., 2114., along);
        let deck = if z <= 2070 {
            approach
        } else {
            2719. - 0.29 * (along - 2070.)
        };
        for x in (454..=710).step_by(2) {
            let at = x as f64;
            let across = ease(454., 480., at) * ease(710., 575., at);
            let shoulder = deck - 0.30 * (at - 480.).max(0.)
                + 4. * ease(459., 484., at) * ease(540., 484., at);
            let h = &mut side.ground[row + x / 2];
            *h = lerp(f64::from(*h), shoulder, across * blend) as f32;
        }
    }
    let mut shoulder = Vec::new();
    for z in (2070..=2392).step_by(2) {
        for x in (366..=748).step_by(2) {
            let (s, cross) = station(x as f64, z as f64);
            // End the wall before Small. Its unbanked landing is the
            // common run-out for the last bend and the park.
            let w = ease(2350., 2323., z as f64)
                * ease(0., 18., s)
                * ease(END + 8., END - 48., s)
                * ease(76., 47., cross.abs())
                * ease(2200., 2185., z as f64).max(ease(564., 586., x as f64));
            if w == 0. {
                continue;
            }
            let grade = curve(
                &[
                    (0., 2719.),
                    (22., 2718.2),
                    (46., 2715.4),
                    (74., 2709.2),
                    (108., 2698.),
                    (156., 2680.),
                    (220., 2661.),
                    (285., 2644.),
                    (334., 2631.),
                    (390., 2617.5),
                    (END, 2607.5),
                ],
                s,
                false,
            );
            // Start the banking under the skis before the wall. A round
            // transition keeps a fast skier supported through the exit.
            let bank = |off: f64| {
                let u = off.max(0.);
                let d = (u - 36.).clamp(0., 15.);
                let t = u.min(36.) + d * (1. - d / 30.);
                t * t
            };
            let first = ease(0., 42., s) * ease(A + 94., A - 33., s);
            let outside = ease(A - 8., B + 63., s) * ease(C + 68., C - 30., s);
            let last = ease(C - 38., C + 50., s) * ease(END + 2., END - 86., s);
            let y = grade
                + 0.046 * first * bank(cross - 1.)
                + 0.026 * outside * bank(-cross)
                + 0.017 * last * bank(cross)
                + 0.0025 * cross * cross * ease(10., 56., s);

            // Carry the fall line straight through the change of edges.
            // At the tangent the two radii otherwise give different speeds
            // of descent to a skier riding wide of the centre line.
            let dx = x as f64 - 650.;
            let dz = z as f64 - 2235.;
            let apron = 2638.0 - 0.22 * dz - 0.19 * dx
                + 0.001 * (dx - 0.30 * dz).powi(2)
                + 0.019 * bank(dx - 10. - 0.26 * dz);
            let through =
                ease(-85., -5., dz) * ease(98., 42., dz) * ease(-42., -2., dx) * ease(72., 46., dx);
            let y = lerp(y, apron, through);
            // Give the first wide entry room to come down along the bank.
            let rideout = ease(465., 522., x as f64)
                * ease(644., 578., x as f64)
                * ease(2140., 2175., z as f64);
            let y = y + rideout * 0.065 * (z as f64 - 2140.);
            let h = &mut side.ground[z / 2 * n + x / 2];
            *h = lerp(f64::from(*h), y, w) as f32;
            if x % 4 == 0 && z % 4 == 0 && w > 0.3 {
                side.mask[z / 4 * m + x / 4] |= BUILT | CLEAR | GROOM | TRAIL;
            }
            // Stay two 4 m material cells beyond the net so the riding
            // face keeps its slope, snow cover and grip.
            let exit = ease(2150., 2218., z as f64)
                * ease(2312., 2270., z as f64)
                * ease(52., 27., cross.abs());
            let smooth = ease(10., 35., s)
                * ease(A + 46., A, s)
                * ease(47., 51., cross)
                * ease(74., 54., cross)
                * ease(2196., 2180., z as f64);
            let turn = ease(12., 25., s)
                * ease(B + 58., B + 19., s)
                * ease(-5., 14., cross)
                * ease(48., 36., cross);
            let smooth = smooth.max(exit).max(turn);
            if smooth > 0. {
                shoulder.push((z / 2 * n + x / 2, smooth as f32, 0.));
            }
        }
    }
    open_merge(side);
    let h = &mut side.ground;
    for _ in 0..40 {
        for &mut (i, weight, ref mut next) in &mut shoulder {
            let mean = (h[i - 1] + h[i + 1] + h[i - n] + h[i + n]) * 0.25;
            *next = h[i] + weight * (mean - h[i]);
        }
        for &(i, _, next) in &shoulder {
            h[i] = next;
        }
    }
}

// Feather the outer wall into Small before either skier reaches the
// crossing. The log and the groomed lane on its far side stay put.
fn open_merge(side: &mut Mountainside) {
    let n = side.n();
    for z in (2264..2354).step_by(2) {
        for x in (600..708).step_by(2) {
            let (u, v) = (x as f64, z as f64);
            let fade = ease(600., 640., u)
                * ease(708., 680., u)
                * ease(2264., 2297., v)
                * ease(2354., 2335., v);
            let shelf = 2622.5 - 0.173 * (u - 640.) - 0.079 * (v - 2335.);
            let h = &mut side.ground[z / 2 * n + x / 2];
            let old = f64::from(*h);
            *h = lerp(old, old.min(shelf), fade) as f32;
        }
    }
}
