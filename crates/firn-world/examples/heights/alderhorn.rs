//! The south face has a hanging valley above the village. Over the divide,
//! the high headwall and both shoulder passes feed a single northern cirque.
//! Keep the broad pitches here and the actual pistes in alderhorn.ron.
use super::{Grid, curve, ease, erode, lerp, noise};

const FALL: &[(f64, f64)] = &[
    (0., 2835.),
    (200., 2740.),
    (430., 2611.),
    (650., 2440.),
    (825., 2295.),
    (1030., 2180.),
    (1260., 2064.),
    (1410., 2011.),
    (1510., 1985.),
    (1570., 1976.),
    (1650., 1959.),
    (1820., 1908.),
    (2040., 1842.),
    (2270., 1776.),
    (2510., 1710.),
    (2760., 1650.),
    (2930., 1612.),
    (3050., 1594.),
    (3150., 1588.),
    (3328., 1585.),
];

fn face(x: f64, z: f64) -> f64 {
    let cone = |cx: f64, cz: f64, a: f64, b: f64| {
        let u = (x - cx) / a;
        let v = (z - cz) / b;
        (-u * u - v * v).exp()
    };
    let d = x - 1664.;
    let basic = curve(FALL, z);
    let far = ease(610., 1490., d.abs());
    let mountain = ease(1510., 910., z);
    let apron = ease(1560., 1870., z) * ease(3010., 2640., z);
    let bank = (d.abs() - 335.).max(0.);
    let shoulder = bank * bank * (0.000125 + 0.00009 * mountain)
        + far * (104. + 91. * noise(57, x / 315., z / 476.) + 34. * noise(71, x / 96., z / 135.));
    // Three ribs, the central one curls east at its foot. Keep two
    // continuous, concave snowfields between the broken spurs.
    let crest = 1718. + 27. * (z / 114.).sin() + 0.20 * (z - 640.).max(0.);
    let tooth = cone(crest, 304., 110., 290.);
    let centre = cone(crest, 684., 103., 348.);
    let west = cone(915. + 0.20 * z, 578., 106., 325.);
    let east = cone(2538. - 0.12 * z, 688., 172., 430.);
    let flanks = 282. * tooth + 119. * centre + 193. * west + 131. * east;
    let ribs =
        flanks * (1. + 0.20 * noise(73, x / 63., z / 90.) + 0.07 * noise(74, x / 23., z / 30.));
    let basins = 54. * cone(1295., 677., 227., 269.) + 62. * cone(2112., 735., 218., 320.);
    let shelves = 114. * cone(576., 118., 250., 223.)
        + 104. * cone(2830., 103., 205., 269.)
        + 58. * cone(673., 1141., 114., 266.)
        + 64. * cone(2320., 1340., 106., 229.);
    let crags =
        mountain * (17. * noise(123, x / 128., z / 157.) + 4. * noise(22, x / 64., z / 80.));
    // The lower valley divides into a creek on the west and a rolling
    // shoulder on the east. Leave the centre hospitable to the pistes.
    let woods = apron * (7. * noise(24, x / 142., z / 170.) + 2.8 * noise(64, x / 61., z / 76.));
    let stream = 36.
        * cone(
            914. + 0.31 * (z - 1910.) + 47. * (z / 142.).sin(),
            1980.,
            107.,
            577.,
        );
    let moraine = 52. * cone(2250., 2180., 146., 454.) + 24. * cone(1173., 1970., 88., 206.);
    basic + shoulder + ribs + shelves - basins + crags + woods + moraine - stream
}

fn front() -> Grid {
    let mut hill = Grid::new(3328., face);
    erode(&mut hill, 44, 0.006, 0.15);
    // The old glacier polished a terrace through the middle of the hill.
    // People can stop and regroup here or carry speed onto any lower line.
    hill.change(|x, z, h| {
        let bench =
            ease(490., 175., (x - 1664.).abs()) * ease(1280., 1480., z) * ease(1790., 1610., z);
        let village = ease(510., 180., (x - 1664.).abs()) * ease(2650., 2990., z);
        let amount = bench.max(village);
        h + (curve(FALL, z) - h) * amount
    });
    // Entries to the two bowls extend behind their starts, and ease out
    // where the bowls meet. The notch is between the wide face and the horn.
    hill.grade(
        &[
            (1328., 140., 2772.),
            (1328., 254., 2719.),
            (1255., 427., 2604.),
            (1210., 629., 2443.),
            (1280., 824., 2265.),
            (1394., 1040., 2174.),
            (1502., 1224., 2081.),
            (1616., 1428., 2005.),
            (1664., 1570., 1976.),
        ],
        49.,
        112.,
        1.6,
    );
    hill.grade(
        &[
            (1328., 208., 2740.),
            (1412., 350., 2655.),
            (1494., 482., 2568.),
            (1525., 605., 2471.),
            (1499., 736., 2366.),
            (1466., 907., 2245.),
            (1394., 1040., 2174.),
            (1458., 1150., 2117.),
        ],
        24.,
        62.,
        1.4,
    );
    hill.grade(
        &[
            (2278., 209., 2737.),
            (2246., 328., 2688.),
            (2170., 498., 2570.),
            (2077., 684., 2406.),
            (2048., 885., 2247.),
            (2022., 1066., 2164.),
            (1895., 1235., 2076.),
            (1784., 1381., 2020.),
            (1698., 1499., 1987.),
            (1664., 1570., 1976.),
        ],
        43.,
        117.,
        1.5,
    );
    // A sweeping red road tracks around the rock to the east.
    hill.grade(
        &[
            (2246., 328., 2688.),
            (2318., 476., 2599.),
            (2350., 662., 2496.),
            (2292., 850., 2389.),
            (2198., 1018., 2273.),
            (2110., 1200., 2162.),
            (2076., 1400., 2058.),
            (1998., 1594., 1979.),
            (1927., 1752., 1929.),
            (1900., 1840., 1902.),
        ],
        31.,
        73.,
        1.1,
    );
    // The western forest follows the direction of the creek, then leaves it.
    hill.grade(
        &[
            (722., 610., 2545.),
            (760., 744., 2473.),
            (803., 903., 2384.),
            (883., 1074., 2272.),
            (986., 1240., 2160.),
            (1046., 1402., 2076.),
            (1012., 1600., 2022.),
            (913., 1798., 1965.),
            (899., 1983., 1905.),
            (984., 2157., 1837.),
            (1082., 2320., 1781.),
            (1150., 2506., 1716.),
            (1270., 2690., 1661.),
            (1430., 2850., 1628.),
            (1562., 2978., 1605.),
            (1658., 3070., 1592.),
        ],
        27.,
        80.,
        1.2,
    );
    // The timing hill, with space for a run-out below both finishes.
    hill.grade(
        &[
            (1360., 1530., 1980.),
            (1360., 1700., 1912.),
            (1360., 1790., 1887.),
            (1360., 2010., 1844.),
            (1360., 2280., 1789.),
            (1360., 2490., 1749.),
            (1360., 2570., 1733.),
            (1414., 2690., 1681.),
            (1502., 2806., 1639.),
        ],
        78.,
        98.,
        0.45,
    );
    // Lower park and the floor into which the exact pipe walls are set.
    hill.grade(
        &[
            (1927., 1660., 1956.),
            (1927., 1820., 1908.),
            (1927., 2040., 1842.),
            (1927., 2270., 1775.),
            (1927., 2510., 1710.),
            (1918., 2630., 1680.),
            (1846., 2802., 1639.),
            (1730., 2970., 1605.),
        ],
        91.,
        94.,
        0.3,
    );
    hill
}

// The outlying ridges drain into a single north-facing trough. The gentler
// shoulders roll over the divide and down either side of the old valley.
fn rim(x: f64, z: f64) -> f64 {
    let bed = curve(
        &[
            (0., 1634.),
            (245., 1640.),
            (360., 1650.),
            (490., 1667.),
            (630., 1701.),
            (741., 1740.),
            (835., 1780.),
            (1100., 1980.),
            (1440., 2390.),
            (1760., 2810.),
            (2100., 3040.),
            (2460., 2880.),
            (2960., 2560.),
            (3680., 2050.),
            (4530., 1830.),
            (5376., 1710.),
        ],
        z,
    );
    let d = x - 3296.;
    let flank = ease(2080., 1040., z) * if d < 0. { 0.34 } else { 0.28 };
    let wall = flank * (d.abs() - 94.).max(0.) + 275. * ease(1040., 2060., z);
    let ridge =
        |cx: f64, cz: f64, w: f64, l: f64| (-((x - cx) / w).powi(2) - ((z - cz) / l).powi(2)).exp();
    // Two sweeping lateral moraines, a hanging glacier and a comb of
    // granite running down the east wall. Break up the exposed rock.
    let rib = 414. * ridge(2270. - 0.62 * z, 1430., 405., 617.)
        + 217. * ridge(1490. - 0.52 * z, 1200., 146., 406.)
        + 285. * ridge(3340. - 0.48 * z, 1500., 165., 456.)
        + 326. * ridge(3630. - 0.16 * z, 1510., 221., 532.)
        + 301. * ridge(3900. + 0.30 * z, 1500., 160., 580.)
        + 147. * ridge(4260. + 0.26 * z, 1820., 105., 410.);
    // Raise a broad shelf of ice under each hanging valley.
    let shelves = 142. * ridge(1740. - (z - 945.), 880., 631., 476.)
        + 277. * ridge(3880. - 0.66 * (z - 1030.).max(0.), 1280., 412., 587.);
    let grain = noise(81, (x + 0.33 * z) / 116., z / 202.);
    let rock = rib * (1. + 0.22 * grain + 0.09 * noise(82, x / 43., z / 69.));
    let outer = x.min(5376. - x);
    let spurs = 204. * ease(334., 0., outer)
        + 71. * ridge(820., 2160., 122., 191.)
        + 196. * ridge(680. + 0.31 * (z - 2700.), 2690., 127., 383.)
        + 228. * ridge(4710. - 0.29 * (z - 2800.), 2790., 142., 431.);
    let snow = 58. * noise(83, x / 291., z / 377.) + 23. * grain + 7. * noise(84, x / 51., z / 89.);
    let wild = ease(130., 580., d.hypot((z - 340.).max(0.) * 0.48));
    let bank = 208. * ease(440., 0., z) * ease(110., 820., d.abs());
    let pass = ease(1430., 2020., z) * ease(1380., 2390., x) * ease(4410., 3640., x);
    // Ice has cut low passes through the divide and down both shoulders.
    let ice = 115. * ease(2190., 2730., z)
        + 153. * ridge(4960., 2050., 403., 846.)
        + 127. * ridge(420., 1610., 430., 693.)
        + 201. * ridge(1200., 1840., 303., 319.)
        + 87. * ridge(4441., 1940., 151., 149.);
    bed + wall + bank + wild * (rock + spurs + snow + shelves) - ice - 433. * pass
}

// In coordinates along and across Freefall, the shelf, five steep pitches
// and the first part of the runout. The run bends due north below the last
// pitch. Leave 180 m either side for the detailed cut in the ski grid.
fn headwall(x: f64, z: f64, ground: f64) -> f64 {
    let (dx, dz) = (x - 1488., z - 2128.);
    let s = 0.8 * dx - 0.6 * dz;
    let t = 0.6 * dx + 0.8 * dz;
    let foot = ease(1250., 2040., s);
    let edge = if t < 0. {
        423. + 82. * ease(120., 691., s) - 275. * foot
    } else {
        618. - 76. * ease(125., 515., s) - 111. * foot
    };
    let weight = ease(-530., -210., s) * ease(2310., 2140., s) * ease(edge, 180., t.abs());
    if weight == 0. {
        return ground;
    }
    let fall = curve(
        &[
            (-530., 3500.),
            (-310., 4160.),
            (-206., 4410.),
            (-80., 4298.),
            (0., 4260.),
            (50., 4228.),
            (300., 3858.),
            (410., 3780.),
            (675., 3388.),
            (765., 3324.),
            (1045., 2910.),
            (1155., 2834.),
            (1415., 2449.),
            (1515., 2376.),
            (1855., 1873.),
            (2000., 1820.),
            (2137.4, 1780.),
            (2245., 1740.),
            (2342., 1701.),
        ],
        s,
    );
    let crest = ease(-65., -198., s) * (48. * noise(85, s / 87., t / 59.) - 0.002 * t * t);
    lerp(ground, fall + crest, weight)
}

pub(super) fn draw() -> Grid {
    // Erode and grade the original tile in its own coordinates. In
    // particular, erosion uses the post indices as part of its seed.
    let valley = front();
    let mut hill = Grid::new(5376., rim);
    passes(&mut hill);
    // Round the broad cuts before joining the native tile. Only the high
    // western headwall reaches inside its boundary, above White Pines.
    hill = hill.blur(8.);
    hill.change(|x, z, h| {
        let (u, v) = (x - 1024., z - 2048.);
        let dx = u - u.clamp(0., 3328.);
        let dz = v.min(0.);
        let edge = ease(0., 212., dx.hypot(dz));
        // Reflect the edge slope into the join so the sides drain
        // uninterrupted across the old boundary.
        let reflected = 2. * valley.at(u, v) - valley.at(u - 2. * dx, v - 2. * dz);
        let ground = lerp(reflected, h, edge);
        headwall(x, z, ground)
    });
    hill
}

// Start each cut behind its drop so the skier starts on the downhill
// pitch. Carry the three southbound cuts just into the original tile,
// where the narrower pistes take over on the two-metre grid.
fn passes(hill: &mut Grid) {
    // Ptarmigan
    hill.grade(
        &[
            (805., 2157., 3384.),
            (768., 2112., 3362.),
            (636., 1952., 3268.),
            (490., 1820., 3180.),
            (388., 1680., 3105.),
            (324., 1520., 3020.),
            (324., 1348., 2936.),
            (388., 1170., 2849.),
            (520., 1032., 2760.),
            (718., 904., 2672.),
            (882., 814., 2600.),
            (1004., 704., 2524.),
            (1138., 566., 2432.),
            (1302., 477., 2362.),
            (1486., 456., 2300.),
            (1718., 505., 2239.),
            (1924., 536., 2168.),
            (2118., 506., 2112.),
            (2316., 469., 2056.),
            (2496., 508., 1998.),
            (2704., 596., 1903.),
            (2856., 627., 1835.),
            (2992., 630., 1782.),
            (3112., 614., 1739.),
            (3208., 586., 1704.),
            (3266., 548., 1680.),
            (3296., 490., 1667.),
            (3296., 360., 1650.),
            (3296., 215., 1639.),
        ],
        64.,
        181.,
        2.1,
    );
    // Sundial
    hill.grade(
        &[
            (4562., 2113., 3307.),
            (4608., 2072., 3275.),
            (4768., 1928., 3158.),
            (4936., 1808., 3011.),
            (5052., 1660., 2868.),
            (5090., 1484., 2726.),
            (5057., 1320., 2630.),
            (4984., 1188., 2521.),
            (4872., 1084., 2415.),
            (4726., 1026., 2338.),
            (4532., 998., 2266.),
            (4352., 950., 2190.),
            (4178., 859., 2118.),
            (3994., 762., 2064.),
            (3812., 708., 1992.),
            (3648., 688., 1901.),
            (3490., 652., 1794.),
            (3378., 592., 1707.),
            (3324., 530., 1676.),
            (3296., 490., 1667.),
            (3296., 360., 1650.),
            (3296., 215., 1639.),
        ],
        52.,
        155.,
        2.6,
    );
    // Cold Storage
    hill.grade(
        &[
            (1188., 1613., 3442.),
            (1232., 1536., 3400.),
            (1312., 1396., 3307.),
            (1356., 1254., 3142.),
            (1410., 1128., 3001.),
            (1500., 1018., 2884.),
            (1630., 941., 2747.),
            (1772., 904., 2612.),
            (1938., 865., 2518.),
            (2098., 800., 2396.),
            (2216., 704., 2228.),
            (2336., 610., 2104.),
            (2476., 565., 2025.),
            (2602., 574., 1950.),
            (2704., 596., 1903.),
            (2856., 627., 1835.),
        ],
        41.,
        126.,
        3.4,
    );
    // Long Shadows
    hill.grade(
        &[
            (797., 2177., 3365.),
            (768., 2224., 3342.),
            (660., 2398., 3239.),
            (521., 2534., 3114.),
            (376., 2686., 2966.),
            (304., 2860., 2826.),
            (322., 3048., 2694.),
            (406., 3216., 2595.),
            (564., 3330., 2501.),
            (754., 3396., 2428.),
            (932., 3484., 2356.),
            (1090., 3574., 2300.),
        ],
        51.,
        131.,
        2.1,
    );
    // Daybreak
    hill.grade(
        &[
            (4574., 2146., 3290.),
            (4608., 2192., 3260.),
            (4712., 2332., 3158.),
            (4862., 2470., 3027.),
            (5036., 2600., 2890.),
            (5136., 2764., 2754.),
            (5144., 2938., 2678.),
            (5080., 3094., 2596.),
            (4960., 3214., 2518.),
            (4800., 3290., 2456.),
            (4636., 3398., 2398.),
            (4490., 3560., 2330.),
            (4300., 3736., 2257.),
        ],
        48.,
        169.,
        1.8,
    );
    // Homeward
    hill.grade(
        &[
            (3486., 1668., 3118.),
            (3456., 1744., 3070.),
            (3404., 1876., 2966.),
            (3358., 2010., 2885.),
            (3318., 2144., 2820.),
        ],
        48.,
        120.,
        1.2,
    );
    // Fishhook
    hill.grade(
        &[
            (3412., 1693., 3130.),
            (3456., 1624., 3085.),
            (3544., 1486., 2971.),
            (3652., 1389., 2815.),
            (3774., 1306., 2629.),
            (3860., 1202., 2466.),
            (3896., 1080., 2329.),
            (3861., 951., 2219.),
            (3800., 841., 2089.),
            (3730., 753., 1979.),
            (3648., 688., 1901.),
            (3490., 652., 1794.),
        ],
        41.,
        114.,
        2.6,
    );
    // The outfall and the open apron at North Star.
    hill.grade(
        &[
            (3088., 928., 1820.),
            (3190., 835., 1780.),
            (3254., 741., 1740.),
            (3292., 630., 1701.),
            (3296., 490., 1667.),
            (3296., 360., 1650.),
            (3296., 215., 1639.),
        ],
        61.,
        86.,
        0.9,
    );
}
