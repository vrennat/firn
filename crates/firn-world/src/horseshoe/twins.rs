use crate::{
    Mountainside,
    generate::CLEAR,
    water::{Basin, bank},
};
use firn_sim::math::hypot;

// Surveyed elevation and blend weight, both little-endian u16. The
// elevation is in 4 cm steps above 1500 m. Four-metre spacing preserves
// the two low islands and the thin moraine separating the skim pond.
// Zero weight keeps the finished grades along every marked descent.
pub(super) const SURVEY: &[u8; 601 * 701 * 4] =
    include_bytes!("../../../../data/mountains/twins.heights");

pub(crate) const BASINS: &[Basin] = &[
    Basin {
        level: 1820.,
        seed: (2500, 2800),
        clearings: 14,
        shore: &[
            bank(2116., 2300., 0.8, -0.6),
            bank(2716., 2220., 0.6, 0.8),
            bank(2992., 2764., 0.8, -0.6),
            bank(3232., 3012., -0.8, 0.6),
            bank(3448., 3248., -0.8, 0.6),
            bank(3376., 3776., 0., -1.),
            bank(3044., 4136., -1., 0.),
            bank(2820., 3760., 0.8, 0.6),
            bank(2656., 3996., -0.6, 0.8),
            bank(2080., 4012., -0.6, -0.8),
            bank(2192., 3648., 0., 1.),
            bank(2416., 3336., 0.8, -0.6),
            bank(1860., 3048., -0.8, -0.6),
            bank(1868., 2684., 0.8, -0.6),
            bank(2716., 2232., 0.6, 0.8),
            bank(2176., 2260., -0.6, 0.8),
            bank(2776., 2276., 1.0, 0.0),
            bank(2092., 2316., 0.8, -0.6),
            bank(2044., 2412., 0.0, 1.0),
            bank(2044., 2416., 0.6, -0.8),
            bank(2632., 2444., 0.8, 0.6),
            bank(2656., 2444., 0.6, -0.8),
            bank(2644., 2452., 0.8, -0.6),
            bank(2008., 2460., 0.8, -0.6),
            bank(2000., 2516., 0.0, 1.0),
            bank(1984., 2612., 0.6, -0.8),
            bank(1976., 2616., -0.8, 0.6),
            bank(1972., 2620., 0.8, -0.6),
            bank(1904., 2652., -0.6, 0.8),
            bank(3084., 2724., -0.8, 0.6),
            bank(1812., 2728., -0.6, 0.8),
            bank(3084., 2804., -0.8, 0.6),
            bank(2924., 2808., 0.8, -0.6),
            bank(3000., 2824., -0.8, -0.6),
            bank(3040., 2824., -1.0, 0.0),
            bank(2956., 2828., -0.8, -0.6),
            bank(3328., 2972., -1.0, 0.0),
            bank(1780., 2988., 0.8, 0.6),
            bank(3176., 3044., 0.6, -0.8),
            bank(1916., 3068., -0.6, -0.8),
            bank(1984., 3092., 1.0, 0.0),
            bank(3128., 3100., 0.6, -0.8),
            bank(2012., 3136., 0.8, 0.6),
            bank(2088., 3164., -0.6, -0.8),
            bank(3096., 3184., 0.8, 0.6),
            bank(2456., 3212., 1.0, 0.0),
            bank(2380., 3216., 1.0, 0.0),
            bank(2508., 3244., 0.0, 1.0),
            bank(3296., 3244., -1.0, 0.0),
            bank(3220., 3252., -0.8, 0.6),
            bank(3148., 3256., -0.8, -0.6),
            bank(3480., 3256., -1.0, 0.0),
            bank(3384., 3280., 1.0, 0.0),
            bank(2472., 3316., 0.6, -0.8),
            bank(2372., 3416., -0.6, 0.8),
            bank(3472., 3472., -0.6, 0.8),
            bank(2304., 3484., -0.6, 0.8),
            bank(2252., 3512., -0.8, 0.6),
            bank(3456., 3516., 0.0, -1.0),
            bank(2204., 3528., 1.0, 0.0),
            bank(2108., 3584., 0.8, -0.6),
            bank(3432., 3588., -0.6, 0.8),
            bank(3400., 3648., -0.6, 0.8),
            bank(3376., 3712., 0.0, -1.0),
            bank(2176., 3740., 0.6, -0.8),
            bank(2884., 3784., 0.0, 1.0),
            bank(2088., 3788., 0.8, -0.6),
            bank(2772., 3808., -0.6, 0.8),
            bank(2032., 3812., 0.6, -0.8),
            bank(2448., 3848., -1.0, 0.0),
            bank(3372., 3848., -0.6, 0.8),
            bank(2884., 3852., 0.0, -1.0),
            bank(2260., 3856., 0.8, -0.6),
            bank(2504., 3868., -0.8, -0.6),
            bank(2724., 3872., 0.6, -0.8),
            bank(2204., 3876., -1.0, 0.0),
            bank(3332., 3896., -0.6, 0.8),
            bank(2160., 3904., -0.8, 0.6),
            bank(2268., 3908., 0.6, -0.8),
            bank(2520., 3908., 0.6, 0.8),
            bank(2884., 3912., 0.0, -1.0),
            bank(2380., 3916., 0.6, -0.8),
            bank(2380., 3920., 0.6, -0.8),
            bank(3276., 3924., 0.8, -0.6),
            bank(2100., 3936., 0.6, 0.8),
            bank(2692., 3936., 0.0, -1.0),
            bank(2044., 3948., -1.0, 0.0),
            bank(1948., 3956., -0.6, -0.8),
            bank(3228., 3960., 0.6, -0.8),
            bank(2244., 3964., -0.6, 0.8),
            bank(2912., 3964., 0.6, 0.8),
            bank(2220., 3988., 0.8, -0.6),
            bank(2540., 3996., 0.0, -1.0),
            bank(3236., 4044., 0.0, -1.0),
            bank(2944., 4048., 0.0, -1.0),
            bank(2616., 4056., -0.8, 0.6),
            bank(2548., 4084., 0.0, -1.0),
            bank(3164., 4092., 0.8, -0.6),
            bank(2964., 4112., 0.0, -1.0),
            bank(3100., 4112., -1.0, 0.0),
        ],
    },
    Basin {
        level: 1820.,
        seed: (2080, 4100),
        clearings: 3,
        shore: &[
            bank(1992., 4144., 0.6, -0.8),
            bank(2152., 4048., 0.8, -0.6),
            bank(2112., 4156., 0.6, -0.8),
            bank(2096., 4024., -0.8, 0.6),
            bank(2044., 4060., 0.8, -0.6),
            bank(2152., 4112., -0.8, 0.6),
            bank(2056., 4180., 0.8, -0.6),
        ],
    },
];

pub(super) fn fill(side: &mut Mountainside) {
    let (n, m) = (side.n(), side.m());
    let at = |k: usize| {
        let [a, b, c, d] = SURVEY.as_chunks::<4>().0[k];
        let y = 1500. + f32::from(u16::from_le_bytes([a, b])) * 0.04;
        let w = f32::from(u16::from_le_bytes([c, d])) / 65535.;
        (w * y, w)
    };
    for j in 0..700 {
        for i in 0..600 {
            let k = j * 601 + i;
            let (a, b, c, d) = (at(k), at(k + 1), at(k + 601), at(k + 602));
            let (x, z) = (350 + i, 450 + j);
            let p = 2 * (z * n + x);
            for (index, y, weight) in [
                (p, a.0, a.1),
                (p + 1, (a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5),
                (p + n, (a.0 + c.0) * 0.5, (a.1 + c.1) * 0.5),
                (
                    p + n + 1,
                    (a.0 + b.0 + c.0 + d.0) * 0.25,
                    (a.1 + b.1 + c.1 + d.1) * 0.25,
                ),
            ] {
                if weight > 0. {
                    side.ground[index] = side.ground[index] * (1. - weight) + y;
                }
            }
            if a.1 > 0. && side.ground[p] <= 1821. {
                side.mask[z * m + x] |= CLEAR;
            }
        }
    }
    divide(side);
    shuttles(side);
    // Clear only the designated cut lanes. The other exits clear only a ski lane
    // so adding one does not reroll the forest below it in map order.
    for bank in BASINS.iter().flat_map(|b| &b.shore[..b.clearings]) {
        for j in -12..=12 {
            for i in -12..=12 {
                let (dx, dz) = (f64::from(i) * 4., f64::from(j) * 4.);
                let d = (dx * bank.heading.x + dz * bank.heading.z).clamp(0., 40.);
                if hypot(dx - d * bank.heading.x, dz - d * bank.heading.z) < 7. {
                    let (x, z) = ((bank.x + dx) as usize / 4, (bank.z + dz) as usize / 4);
                    side.mask[z * m + x] |= CLEAR;
                }
            }
        }
    }
}

// Smooth the spurs over which the two Icehouse shuttles climb. The
// western line spans the inlet between the two noses of the moraine.
// Work in horizontal metres along each line, with the bed left open.
fn shuttles(side: &mut Mountainside) {
    use firn_sim::math::{lerp, smoothstep as ease};
    const WEST: &[(f64, f64)] = &[
        (170., 1680.),
        (322., 1710.),
        (470., 1767.),
        (620., 1810.),
        (770., 1828.),
        (917., 1826.),
        (1066., 1829.),
        (1214., 1857.),
        (1363., 1882.),
        (1511., 1906.),
        (1660., 1926.),
        (1808., 1965.),
        (1957., 2036.),
        (2106., 2134.),
        (2254., 2231.),
        (2403., 2312.),
    ];
    const EAST: &[(f64, f64)] = &[
        (145., 1674.),
        (265., 1695.),
        (384., 1737.),
        (504., 1788.),
        (623., 1823.),
        (743., 1832.),
        (862., 1833.),
        (982., 1833.),
        (1101., 1837.),
        (1221., 1847.),
        (1340., 1870.),
        (1460., 1918.),
        (1579., 1997.),
        (1698., 2092.),
        (1818., 2164.),
    ];
    let n = side.n();
    for (x0, z0, dx, dz, grade) in [
        (2652., 4844., -1268., -2072., WEST),
        (2752., 4840., 1008., -1544., EAST),
    ] {
        let length = hypot(dx, dz);
        let (ux, uz) = (dx / length, dz / length);
        for z in (2760..=4670).step_by(2) {
            let dz = z as f64 - z0;
            let center = x0 + dz * ux / uz;
            for x in ((center as usize - 180) / 2)..=((center as usize + 180) / 2) {
                let dx = 2. * x as f64 - x0;
                let across = (dz * ux - dx * uz).abs();
                let along = dx * ux + dz * uz;
                let shoulder = lerp(135., 62., ease(820., 940., along));
                if across >= shoulder || !(185. ..length - 32.).contains(&along) {
                    continue;
                }
                let mut w = ease(shoulder, 11., across)
                    * ease(185., 320., along)
                    * ease(length - 32., length - 108., along);
                let h = &mut side.ground[z / 2 * n + x];
                let old = f64::from(*h);
                if along > 885. {
                    w *= ease(1820.5, 1825., old);
                }
                if dx < 0. {
                    w *= 1. - ease(1066., 1076., along) * ease(1214., 1176., along);
                }
                let target = crate::generate::curve(grade, along, false);
                *h = lerp(old, target, w) as f32;
            }
        }
    }
}
// Icehouse occupies the valley floor. The cirque continues behind the
// buildings, leaving the stream an outlet between the two spurs.
fn divide(side: &mut Mountainside) {
    use firn_sim::math::smoothstep as ease;
    let n = side.n();
    for j in 2440..2672 {
        let z = (2 * j) as f64;
        for i in 720..1960 {
            let x = (2 * i) as f64;
            let throat = ease(58., 162., (x - 2680. - 0.12 * (z - 5110.)).abs());
            if throat == 0. {
                continue;
            }
            let rough = |s| crate::generate::noise(396, x / s, z / s);
            let u = x + 32. * rough(92.) + 7. * rough(32.);
            let v = z + 22. * rough(84.) + 6. * rough(19.);
            let mut ridge = 1450_f64;
            for (cx, cz, top, width) in [
                (1590., 5100., 2020., 238.),
                (1860., 5100., 2080., 315.),
                (2080., 5140., 1990., 215.),
                (2330., 5060., 2070., 260.),
                (2490., 5100., 1980., 170.),
                (2880., 5160., 2030., 214.),
                (3080., 5060., 1980., 224.),
                (3290., 5130., 2090., 243.),
                (3540., 5090., 1990., 270.),
                (3720., 5130., 1960., 242.),
            ] {
                let d = hypot((u - cx) / width, (v - cz) / 204.);
                ridge = ridge.max(top - 405. * d);
            }
            let h = &mut side.ground[j * n + i];
            if ridge > f64::from(*h) - 90. {
                let rock =
                    ridge + 56. * rough(65.) + 19. * rough(31.) + 6. * rough(12.) + 2. * rough(6.);
                let rise = (rock - f64::from(*h)).max(0.);
                *h += (rise
                    * throat
                    * ease(4880., 4955., z)
                    * ease(5344., 5264., z)
                    * ease(1440., 1560., x)
                    * ease(3920., 3730., x)
                    * ease(0., 65., rise)) as f32;
            }
        }
    }
}

// East-facing groves continue out along the low points between inlets.
// Preserve clearings at the two lifts, bank exits and marked runs.
pub(crate) fn groves(side: &Mountainside, land: &mut [crate::Land]) {
    use firn_sim::math::smoothstep as ease;
    let m = side.m();
    let n = side.n();
    for j in 533..1024 {
        for i in 444..912 {
            let k = j * m + i;
            if side.mask[k] & CLEAR != 0 {
                continue;
            }
            let tree = &mut land[k];
            let y = side.ground[2 * (j * n + i)] as f64;
            let fill =
                ease(1821., 1829., y) * ease(2040., 1900., y) * ease(0.76, 0.36, tree.slope as f64);
            if fill <= 0. {
                continue;
            }
            let x = (i * 4) as f64;
            let z = (j * 4) as f64;
            let stand = crate::generate::noise(381, x / 67., z / 59.);
            let density =
                (0.18 + 0.57 * ease(-0.7, 0.54, stand) + tree.tree_density as f64 * 0.63).min(0.92);
            tree.tree_density += ((density - tree.tree_density as f64) * fill) as f32;
        }
    }
}
