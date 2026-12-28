//! A hanging valley over a second, inhabited one. The horn splits the two
//! upper cirques. The old moraine at the foot of both is the lift interchange.
//! Keep the broad pitches here and the actual pistes in alderhorn.ron.
use super::{Grid, curve, ease, erode, noise};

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

pub(super) fn draw() -> Grid {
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
