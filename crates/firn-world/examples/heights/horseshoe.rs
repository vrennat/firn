//! The Crown above Horseshoe Lake. Coordinates are east, south, elevation.
use super::{Grid, curve, ease, erode, lerp, noise};

#[path = "horseshoe/east.rs"]
mod east;
#[path = "horseshoe/icehouse.rs"]
mod icehouse;
#[path = "horseshoe/shoulders.rs"]
mod shoulders;

const WEST: &[(f64, f64, f64)] = &[
    (2688., 1648., 2830.),
    (2616., 1704., 2818.),
    (2432., 1816., 2750.),
    (2184., 1920., 2664.),
    (1992., 2048., 2568.),
    (1880., 2224., 2512.),
    (1744., 2400., 2468.),
    (1616., 2512., 2426.),
    (1328., 2688., 2310.),
    (1256., 2732., 2306.),
    (1176., 2776., 2298.),
];

fn basin(x: f64, z: f64) -> f64 {
    let u = x - 2688.;
    let n = |scale| noise(412, x / scale, z / scale);
    let shoulder = (u / 1700.).abs().min(1.);
    let ridge = 190. + 1650. * shoulder.powi(2) + 105. * n(400.);
    let divide = 3900. - 580. * shoulder + 170. * n(340.);
    let across = (z - ridge).abs();
    let high = divide - across * (0.66 + 0.13 * n(650.));
    let folds = 123. * n(310.) + 48. * n(130.) + 17. * n(42.) + 5. * n(17.);
    let rim = 2080. + 530. * ease(1200., 2700., u.abs()) + 240. * n(720.);
    let mountains = high.max(rim) + folds;
    // An irregular glacial hollow with a low outlet at the south shore.
    let r = (u / 756.).hypot((z - 3200.) / 772.) + 0.072 * n(225.) + 0.016 * n(55.);
    let lake = 1820. + (r - 1.).max(0.) * (520. + 80. * n(260.));
    let floor = lerp(lake, mountains.max(1880.), ease(1.06, 1.9, r));
    let outlet = 1820. - (z - 3720.).max(0.) * 0.118;
    lerp(
        floor,
        outlet,
        ease(3750., 3930., z) * ease(400., 50., (u + 145. * n(680.)).abs()),
    )
}

fn crown(x: f64, z: f64, old: f64) -> f64 {
    if !(180. ..1750.).contains(&z) || (x - 2688.).abs() > 670. {
        return old;
    }
    let west = x < 2688.;
    let axis = if west {
        curve(
            &[
                (384., 2688.),
                (456., 2656.),
                (600., 2584.),
                (736., 2552.),
                (832., 2560.),
                (968., 2608.),
                (1088., 2656.),
            ],
            z,
        )
    } else {
        curve(
            &[
                (384., 2688.),
                (456., 2720.),
                (584., 2800.),
                (720., 2824.),
                (832., 2816.),
                (968., 2768.),
                (1088., 2720.),
            ],
            z,
        )
    };
    let keel = curve(
        &[
            (300., 3790.),
            (384., 3780.),
            (400., 3765.),
            (456., 3716.),
            (600., 3592.),
            (736., 3396.),
            (832., 3274.),
            (968., 3120.),
            (1088., 3008.),
            (1192., 2940.),
            (1248., 2908.2),
            (1272., 2904.),
            (1280., 2896.),
            (1352., 2867.2),
            (1400., 2846.),
            (1432., 2838.4),
            (1448., 2837.),
            (1648., 2830.),
            (1750., 2795.),
        ],
        z,
    );
    let sounding = curve(
        &[
            (300., 3790.),
            (384., 3780.),
            (400., 3765.),
            (456., 3716.),
            (584., 3600.),
            (720., 3396.),
            (832., 3254.),
            (968., 3100.),
            (1088., 2996.),
            (1192., 2938.),
            (1280., 2896.),
            (1352., 2866.),
            (1400., 2846.),
            (1432., 2838.4),
            (1448., 2837.),
            (1648., 2830.),
            (1750., 2795.),
        ],
        z,
    );
    let floor = lerp(keel, sounding, ease(2662., 2714., x));
    let cut = (x - axis).abs();
    let neck = if west { 14. } else { 15. };
    let n = |s| noise(412, x / s, z / s);
    let wall = (cut - neck).max(0.);
    // Schist breaks steeply on the inside of each cut. Keep one tapering
    // arête down the middle, low enough to see the far shore over its spine.
    let inside = (x - axis) * (2688. - axis) > 0.;
    let chips = 10. * n(34.) + 4. * n(13.);
    let rib = if inside {
        let spine = (3780. - 0.81 * (z - 384.) - floor).max(0.);
        (wall * 3.2)
            .min(spine + 0.48 * chips - 0.54 * (x - 2688.).abs())
            .max(0.)
    } else {
        (wall * 2.9).min(182.) + ease(0., 28., wall) * (36. * n(74.) + chips)
    };
    let rise =
        (rib + 1.3 * (cut / neck).min(1.).powi(2)) * ease(393., 480., z) * ease(1360., 1010., z);
    let shelf = (x - 2678.).abs();
    let sides = ease(0., 34., shelf - 90.) * (72. + 15. * n(42.) + chips) * ease(1080., 1380., z);
    let reach = ease(450., 55., cut);
    let fin = ease(426., 470., z)
        * ease(750., 500., z)
        * (10. + 4. * n(15.))
        * (1. - (x - 2688.).abs() / 11.).max(0.);
    lerp(
        old,
        floor + rise + fin + sides,
        reach * ease(180., 330., z) * ease(1704., 1648., z),
    )
}

pub(super) fn draw() -> Grid {
    let mut hill = Grid::new(5376., basin);
    erode(&mut hill, 7, 0.07, 0.11);
    // Beyond the waiting shelf the north shore plunges to the frozen lake.
    // A blunt rock nose steers the west turn and leaves the sightline open.
    hill.change(|x, z, h| {
        let across = x - 2688.;
        let face = curve(
            &[
                (1648., 2830.),
                (1720., 2694.),
                (1880., 2320.),
                (2150., 1990.),
                (2432., 1820.),
            ],
            z,
        );
        let wall = face
            + ease(1740., 1870., z)
                * ease(2440., 2210., z)
                * (35. * noise(381, x / 36., z / 100.) + 108. * noise(425, x / 148., z / 182.));
        lerp(
            h,
            wall,
            ease(1550., 1648., z) * ease(2520., 2336., z) * ease(860., 128., across.abs()),
        )
    });
    hill.change(crown);
    // A gully drains the forecourt to the west shore. Without an outlet
    // the flood fill closes the way out and buries the lower terminal.
    hill.grade(
        &[
            (1290., 2590., 2350.),
            (1350., 2688., 2309.),
            (1392., 2704., 2306.),
            (1456., 2848., 2238.),
            (1696., 3060., 2004.),
            (2048., 3192., 1820.),
            (2288., 3200., 1820.),
        ],
        50.,
        184.,
        1.2,
    );
    // Cut the west exit once. Both chutes share the same snow from the fork.
    hill.grade(WEST, 38., 168., 3.);
    hill.grade(WEST, 16., 39., 0.9);
    hill.grade(
        &[
            (2656., 1192., 2940.),
            (2632., 1232., 2918.),
            (2616., 1272., 2904.),
            (2616., 1312., 2883.2),
            (2632., 1360., 2863.),
            (2656., 1400., 2846.),
        ],
        9.,
        22.,
        0.5,
    );
    hill.change(|x, z, y| {
        let along = ((x - 1392.) * 1248. - (z - 2704.) * 2352.) / 2662.594;
        let side = ((x - 1392.) * 2352. + (z - 2704.) * 1248.) / 2662.594;
        let base = lerp(2306., 2310., ease(14., 66., 1392. - x));
        let dock = lerp(
            y,
            base,
            ease(120., 52., (x - 1355.).hypot((z - 2696.) * 1.5)),
        );
        let top = lerp(3784., 3780., ease(2650., 2688., x));
        let gate = lerp(
            dock,
            top,
            ease(76., 27., (x - 2640.).hypot(z - 352.)) * ease(411., 374., z),
        );
        let line = if along < 92.33 {
            2306. + along.max(0.) * 47.21 / 92.33
        } else if along < 2573.75 {
            2353.21 + (along - 92.33) * (3734.35 - 2353.21) / (2573.75 - 92.33)
        } else {
            3784. - (2662.594 - along).max(0.) * 49.65 / (2662.594 - 2573.75)
        };
        // Taper the lift corridor into the ridge before it meets the apron.
        let d = side.abs();
        let band = ease(-65., -20., along) * ease(2720., 2680., along);
        let reach = lerp(
            34.,
            172.,
            ease(145., 340., along) * ease(2250., 1820., along),
        );
        lerp(gate, line, ease(reach, 12., d) * band)
    });
    east::draw(&mut hill);
    // Keep the Crown and the banks of its approaches inside the new spurs.
    let core = hill.y.clone();
    shoulders::draw(&mut hill);
    for (j, row) in hill.y.chunks_mut(hill.posts).enumerate() {
        let z = j as f64 * super::STEP;
        let rim = east::rim(z);
        for (i, y) in row.iter_mut().enumerate() {
            let x = i as f64 * super::STEP;
            let west = ease(1296., 1150. + 114. * ease(2230., 2544., z), x);
            let east = ease(86., 125., x - rim);
            *y = lerp(core[j * hill.posts + i], *y, west + east);
        }
    }
    icehouse::draw(&mut hill);
    for (j, row) in hill.y.chunks_mut(hill.posts).enumerate() {
        let z = j as f64 * super::STEP;
        for (i, y) in row.iter_mut().enumerate() {
            let x = i as f64 * super::STEP;
            let mut old = core[j * hill.posts + i];
            // The west run-out drains over a low saddle. Carry its level
            // across the apron so the new outlet cannot lower either bank.
            if (1264. ..=1440.).contains(&x) && (2640. ..=2720.).contains(&z) {
                old = old.max(2310.38);
            }
            let shore = if x < 2688. {
                ease(1296., 1264., x).max(ease(2720., 2752., z))
            } else {
                ease(3896., 3944., x).max(ease(3256., 3304., z))
            };
            let h = lerp(old, *y, shore);
            // Ease the outlet back to the original south edge. Both the
            // 16-bit height scale and snow bands depend on this low point.
            *y = lerp(
                h.max(1640. - 0.028 * (z - 4880.).max(0.)),
                old,
                ease(5192., 5344., z),
            );
        }
    }
    hill
}
