//! An unmarked fork off the west shoulder of The Notch.
use super::{CARVED, Grid, curve, ease, hypot, lerp, noise};

// Distances down the spur and across it. Ski right of the higher horn to
// take the short drop. The left bank skirts the lip.
fn fork(x: f64, z: f64, hill: f64) -> (f64, f64) {
    let d = -0.68 * (x - 2500.) + 0.733 * (z - 2654.);
    let q = 0.733 * (x - 2500.) + 0.68 * (z - 2654.);
    let band =
        ease(12., 36., d) * ease(149., 90., d) * ease(28., 18., q.abs()) * ease(2468., 2455., x);
    if band == 0. {
        return (hill, 0.);
    }
    let pitch = curve(
        &[
            (10., 2450.),
            (32., 2427.),
            (60., 2394.5),
            (92., 2360.),
            (116., 2339.),
            (150., 2313.),
        ],
        d,
        false,
    );
    let bank = 0.005 * (q.abs() - 15.).powi(2) + 0.04 * q + 0.025 * (q.abs() - 16.).max(0.).powi(2);
    let bowl = pitch + bank * ease(85., 58., d) - 0.40 * q * ease(84., 128., d);
    // Two offset blades of the same outcrop. Steep sides expose stone,
    // with a wider snow saddle on the downhill side of each tip.
    let tooth = |along: f64, side: f64, rise: f64| {
        let a = d - along;
        let b = q - side - a * 0.05;
        let r = hypot(a / (if a < 0. { 9. } else { 12. }), b / 5.1);
        let face = r + 0.11 * noise(271, x / 4., z / 6.);
        rise * ease(1., 0.10, face)
    };
    let stone = tooth(60., -3.7, 16.).max(tooth(63., 3.8, 12.));
    let lip = ease(-3., -11., q);
    let shelf = 2.25 * ease(30., 52., d) * ease(60., 55., d);
    let y = bowl + stone + lip * shelf;
    // Keep the two feet of the North Bowl lift on their natural seats.
    let posts = hypot(x - 2431.6, z - 2691.1).min(hypot(x - 2448.4, z - 2744.5));
    let w = band * ease(6., 12., posts);
    (lerp(hill, y, w), w)
}

pub(super) fn sculpt(land: &mut Grid) {
    // Both patches fit in this rectangle on the 2 m height grid.
    for j in 1310..=1444.min(land.n - 1) {
        let z = (2 * j) as f64;
        for i in 1170..=1264.min(land.n - 1) {
            let x = (2 * i) as f64;
            let h = &mut land.h[j * land.n + i];
            let (mut y, cut) = fork(x, z, f64::from(*h));
            // A stopping place on the high side of the hollow. The low
            // side remains open for the next rider to ski straight by.
            let v = z - 2850. + 0.29 * (x - 2386.);
            let seat = ease(1., 0.48, hypot((x - 2386.) / 28., v / 30.));
            y = lerp(y, 2260. - 0.025 * v - 0.012 * (x - 2386.), seat);
            if cut == 0. && seat == 0. {
                continue;
            }
            *h = y as f32;
            if cut > 0.4 && i % 2 == 0 && j % 2 == 0 {
                land.mask[j / 2 * land.m + i / 2] |= CARVED;
            }
        }
    }
}
