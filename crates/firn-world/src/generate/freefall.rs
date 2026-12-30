//! Freefall. Five headwalls feed a turning gully on Alderhorn's north face.
use super::{CLEAR, Grid, curve, ease, even_out, lerp, noise};
use crate::Descent;
use glam::DVec2;

// Distance down the face and elevation, in metres. Each pair of corners
// between headwalls leaves room to brake and cross onto the next bank.
const PROFILE: &[(f64, f64)] = &[
    (-60., 4271.),
    (0., 4260.),
    (22., 4255.),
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
    (2429.2, 1667.),
    (2507.2, 1650.),
    (2560., 1646.),
];

pub(super) fn sculpt(land: &mut Grid, drop: &Descent, seed: u64) {
    let start = DVec2::from(drop.at);
    let down = DVec2::new(0.8, -0.6);
    let project = |p: DVec2| ((p - start).dot(down), (p - start).dot(down.perp()));
    let line: Vec<_> = std::iter::once(drop.at)
        .chain(drop.line.iter().copied())
        .map(|p| project(p.into()))
        .collect();

    // Smooth both grade and bearing. A sharp change in bearing also puts a
    // step in the outside bank, where a skier checks speed across the fall line.
    let profile = |s: f64| {
        let i = PROFILE.partition_point(|&(d, _)| d < s).max(1);
        let (a, h) = PROFILE[i - 1];
        let (b, k) = PROFILE[i];
        lerp(h, k, (s - a) / (b - a))
    };
    let samples = |f: &dyn Fn(f64) -> f64, spread| {
        let raw: Vec<_> = (-60..=2560).map(|s| f(s as f64)).collect();
        even_out(&raw, spread)
    };
    let bed = samples(&profile, 19.);
    let center = samples(&|s| curve(&line, s, false), 24.);
    let sample = |values: &[f64], d: f64| {
        let u = d + 60.;
        let a = u as usize;
        lerp(values[a], values[a + 1], u - a as f64)
    };

    for j in 0..land.n {
        for i in 0..land.n {
            let p = DVec2::new((i * 2) as f64, (j * 2) as f64);
            let (s, v) = project(p);
            let ends = ease(-55., -12., s) * ease(2505., 2420., s);
            if ends == 0. || !(-500. ..165.).contains(&v) {
                continue;
            }
            // Project onto the local tangent so the bed drains *around*
            // each bend. Fade the banks into the surrounding ridge.
            let k = (sample(&center, s + 1.) - sample(&center, s - 1.)) * 0.5;
            let delta = v - sample(&center, s);
            let side = delta / (1. + k * k).sqrt();
            let weight = ends * ease(115., 58., side.abs());
            if weight == 0. {
                continue;
            }
            let along = (s + delta * k / (1. + k * k)).clamp(-60., 2558.);
            let height = sample(&bed, along);
            let bank = (side * side - 2. * (side.abs() - 48.).max(0.).powi(2))
                * (0.006 + 0.002 * noise(seed, along / 105., side / 64.));
            let h = &mut land.h[j * land.n + i];
            *h = lerp(*h as f64, height + bank, weight) as f32;
            if i % 2 == 0 && j % 2 == 0 && side.abs() < 65. {
                land.mask[j / 2 * land.m + i / 2] |= CLEAR;
            }
        }
    }
}
