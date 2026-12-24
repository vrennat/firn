//! Shapes the snow beside the marked lines: crests, rises, creek beds and wind
//! drifts. The middle of a line keeps the shape its run gave it.
use crate::{
    Mountain,
    generate::noise,
    scenery::{Lines, Model, OPEN, Scenery, Shape, beside, turned},
};
use firn_sim::math::{lerp, sin, smoothstep};
use glam::DVec2;

/// How much of the drifts is left in the middle of a line.
const UNDERFOOT: f64 = 0.16;

/// `h` has posts every 2 m, `n` to a row.
pub(crate) fn sculpt(mountain: &Mountain, h: &mut [f32], n: usize) {
    let scenery = &mountain.scenery;
    let seed = mountain.seed;
    if *scenery == Scenery::default() {
        return;
    }
    let lines = Lines::new(mountain, n.div_ceil(2));
    if scenery.drifts > 0. {
        drift(&lines, scenery.drifts, seed, h, n);
    }
    for shape in &scenery.shapes {
        match *shape {
            Shape::Rib(spot, length, width, height, turn) => {
                let (at, down) = spot.find(mountain);
                // The steep side looks at the line.
                let near = match spot {
                    crate::scenery::Spot::By(_, _, side) if side < 0. => 1.,
                    _ => -1.,
                };
                let axis = turned(down, turn);
                let left = DVec2::new(axis.y, -axis.x);
                each(at, length * 0.5 + 2. * width, n, |k, p| {
                    let (run, side) = ((p - at).dot(axis), (p - at).dot(left) * near);
                    let wander = 0.32 * width * noise(seed ^ 57, run / 19., at.x);
                    let side = side + wander;
                    let along = 2. * run.abs() / length;
                    let crest = smoothstep(1., 0.45, along)
                        * (0.8 + 0.3 * noise(seed ^ 58, run / 13., at.y));
                    let slope = if side > 0. {
                        side / (0.5 * width)
                    } else {
                        -side / (1.7 * width)
                    };
                    let t = (1. - slope).max(0.);
                    // Straight to the crest, eased out at the foot.
                    let rise = height * crest * t * smoothstep(0., 0.35, t);
                    h[k] += (rise * open(&lines, p)) as f32;
                });
            }
            Shape::Knoll(spot, radius, height) => {
                let (at, _) = spot.find(mountain);
                let top = ground(h, n, at) + height;
                each(at, 1.25 * radius, n, |k, p| {
                    let edge = radius * (1. + 0.14 * noise(seed ^ 59, p.x / 9., p.y / 9.));
                    let d = p.distance(at) / edge;
                    let t = smoothstep(1., 0.62, d) * open(&lines, p);
                    let level = top - 0.8 * d * d;
                    h[k] = lerp(f64::from(h[k]), level, t) as f32;
                });
            }
            Shape::Creek(line, from, to, side, width, depth) => {
                let mut near = std::collections::BTreeMap::new();
                for at in (from..to).step_by(2) {
                    let along = at as f64;
                    let bend = 0.55 * width * (sin(along / 23.) + 0.6 * sin(along / 9.7 + side));
                    let (p, _) = beside(mountain, line, at, side + bend);
                    let end = smoothstep(from as f64, from as f64 + 40., along)
                        * smoothstep(to as f64, to as f64 - 40., along);
                    each(p, width, n, |k, q| {
                        let t = (1. - q.distance_squared(p) / (width * width)).max(0.);
                        // Undercut banks over a flat bed.
                        let cut = depth * end * smoothstep(0., 0.62, t);
                        let best = near.entry(k).or_insert(0_f64);
                        *best = best.max(cut * open(&lines, q));
                    });
                }
                for (k, cut) in near {
                    h[k] -= cut as f32;
                }
            }
        }
    }
    let houses = scenery.places.iter().filter_map(|p| {
        let radius = p.what.pad()? * p.size;
        Some((p.at.find(mountain).0, radius))
    });
    let ends = scenery.lifts.iter().flat_map(|l| [l.from, l.to]);
    let stations = ends.map(|at| (at.into(), Model::Station.pad().unwrap_or(0.)));
    for (at, radius) in houses.chain(stations) {
        level(&lines, at, radius, h, n);
    }
}

/// Digs level ground for a house into the slope.
fn level(lines: &Lines, at: DVec2, radius: f64, h: &mut [f32], n: usize) {
    let floor = ground(h, n, at);
    each(at, 1.9 * radius, n, |k, p| {
        let t = smoothstep(1.9, 1., p.distance(at) / radius) * open(lines, p);
        h[k] = lerp(f64::from(h[k]), floor, t) as f32;
    });
}

/// 0 in the middle of a line, 1 beside it.
fn open(lines: &Lines, p: DVec2) -> f64 {
    smoothstep(OPEN - 2., OPEN + 7., lines.off(p.x, p.y))
}
fn ground(h: &[f32], n: usize, p: DVec2) -> f64 {
    let near = crate::weights(p.x, p.y, 2., n);
    near.iter().map(|&(k, w)| f64::from(h[k]) * w).sum()
}
/// Calls `visit` with every post within `reach` of `at` along each axis.
fn each(at: DVec2, reach: f64, n: usize, mut visit: impl FnMut(usize, DVec2)) {
    let posts =
        |c: f64| (((c - reach) * 0.5).max(0.) as usize)..=(((c + reach) * 0.5) as usize).min(n - 1);
    for j in posts(at.y) {
        for i in posts(at.x) {
            visit(j * n + i, DVec2::new(i as f64 * 2., j as f64 * 2.));
        }
    }
}

/// Long, low crests across the slope, blown steep on their lee side.
fn drift(lines: &Lines, height: f64, seed: u64, h: &mut [f32], n: usize) {
    let bed = h.to_vec();
    for j in 2..n - 2 {
        for i in 2..n - 2 {
            let k = j * n + i;
            let (x, z) = (i as f64 * 2., j as f64 * 2.);
            let off = lines.off(x, z);
            let side = smoothstep(90., 55., off);
            if side <= 0. {
                continue;
            }
            let steep = f64::from((bed[k + 2] - bed[k - 2]).hypot(bed[k + 2 * n] - bed[k - 2 * n]));
            let gentle = smoothstep(0.95, 0.6, steep / 8.);
            let share = UNDERFOOT + (1. - UNDERFOOT) * smoothstep(8., 26., off);
            // Crests lie across the wind, which comes over the ridge from the west.
            let (a, b) = (0.86 * x + 0.5 * z, 0.86 * z - 0.5 * x);
            let warp = 7. * noise(seed ^ 61, x / 47., z / 47.);
            let t = (b + warp) / 27. + 0.7 * noise(seed ^ 62, a / 80., b / 55.);
            let t = t - t.floor();
            // A long climb and a short fall.
            let wave = smoothstep(0., 0.74, t) * smoothstep(1., 0.8, t);
            let patch = smoothstep(-0.45, 0.35, noise(seed ^ 63, a / 60., b / 38.));
            h[k] += (height * share * side * gentle * patch * (wave - 0.4)) as f32;
        }
    }
}
