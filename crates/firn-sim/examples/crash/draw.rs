//! Draws a fallen skier as rounded limbs on the snow, without a graphics chip.
use firn_sim::{
    glam::DVec3,
    snapshot::{SkierMode, Snapshot},
    snow::SnowTiles,
    terrain::{Obstacle, ObstacleKind, Terrain},
};
use std::io::Write;

pub const W: usize = 360;
pub const H: usize = 260;

type Rgb = [f64; 3];

/// Each limb: two ends, a radius and a colour.
fn limbs(s: &Snapshot) -> Vec<(DVec3, DVec3, f64, Rgb)> {
    const ORANGE: Rgb = [0.95, 0.42, 0.12];
    const RED: Rgb = [0.75, 0.16, 0.10];
    const YELLOW: Rgb = [0.98, 0.72, 0.15];
    const NAVY: Rgb = [0.10, 0.18, 0.42];
    const BLUE: Rgb = [0.30, 0.50, 0.80];
    let (x, y, z) = (DVec3::X, DVec3::Y, DVec3::Z);
    let mut all = Vec::new();
    for (side, k) in s.skis.iter().enumerate() {
        let c = [[0.05, 0.60, 0.65], [0.15, 0.80, 0.55]][side];
        let c = if k.attached { c } else { [0.65, 0.25, 0.75] };
        for x in [-0.03, 0.03] {
            let at = |z: f64, y: f64| k.pose.point(DVec3::new(x, y, z));
            all.push((at(-0.8, 0.0), at(0.6, 0.0), 0.018, c));
            all.push((at(0.6, 0.0), at(0.88, 0.09), 0.018, c));
        }
    }
    if s.mode != SkierMode::Crashed {
        for b in &s.boots {
            all.push((s.pelvis.p, b.p, 0.07, NAVY));
        }
        all.push((s.pelvis.p, s.upper.p, 0.15, ORANGE));
        all.push((s.upper.p, s.upper.point(y * 0.3), 0.12, ORANGE));
        return all;
    }
    let r = &s.ragdoll;
    let mut part = |i: usize, a: DVec3, b: DVec3, w: f64, c: Rgb| {
        all.push((r[i].point(a), r[i].point(b), w, c));
    };
    part(0, x * 0.06, x * -0.06, 0.135, NAVY);
    part(1, y * 0.03, y * -0.03, 0.13, ORANGE);
    part(2, x * 0.08, x * -0.08, 0.145, ORANGE);
    part(14, x * 0.06, x * -0.06, 0.09, [0.25, 0.27, 0.32]);
    part(3, y * 0.02, y * -0.02, 0.115, [0.12, 0.14, 0.2]);
    part(
        3,
        z * 0.07 + x * 0.05,
        z * 0.07 - x * 0.05,
        0.06,
        [1., 0.85, 0.3],
    );
    for (arm, c) in [(4, RED), (7, YELLOW)] {
        part(arm, y * 0.155, y * -0.155, 0.055, c);
        part(arm + 1, y * 0.135, y * -0.135, 0.048, c);
        part(arm + 2, y * 0.03, y * -0.03, 0.05, [0.1, 0.1, 0.1]);
    }
    for (leg, c) in [(10, NAVY), (12, BLUE)] {
        part(leg, y * 0.215, y * -0.215, 0.085, c);
        part(leg + 1, y * 0.215, y * -0.13, 0.07, c);
    }
    for (leg, k) in [(11, 0), (13, 1)] {
        let boot = s.boots[k];
        let ankle = r[leg].point(y * -0.13);
        all.push((ankle, boot.point(y * -0.08), 0.07, [0.85, 0.85, 0.88]));
        all.push((
            boot.point(y * -0.07 - z * 0.05),
            boot.point(y * -0.08 + z * 0.17),
            0.05,
            [0.85, 0.85, 0.88],
        ));
    }
    all
}

fn capsule(p: DVec3, a: DVec3, b: DVec3, r: f64) -> f64 {
    let (pa, ba) = (p - a, b - a);
    let h = (pa.dot(ba) / ba.length_squared().max(1e-12)).clamp(0., 1.);
    (pa - ba * h).length() - r
}

/// One picture from `eye` toward `at`.
pub fn picture(
    s: &Snapshot,
    ground: &dyn Terrain,
    tiles: &SnowTiles,
    eye: DVec3,
    at: DVec3,
) -> Vec<u8> {
    let f = (at - eye).normalize();
    let right = f.cross(DVec3::Y).normalize();
    let up = right.cross(f);
    let limbs = limbs(s);
    // Rays that pass far from the skier need not look at every limb.
    let ends = || limbs.iter().flat_map(|l| [l.0, l.1]);
    let middle = ends().sum::<DVec3>() / ends().count() as f64;
    let reach = ends().map(|p| p.distance(middle)).fold(0., f64::max) + 0.2;
    let mut solid: Vec<Obstacle> = Vec::new();
    ground.obstacles(at.x, at.z, 12., &mut |o| solid.push(*o));
    // The snow near the skier, dents and all, and an even slope around it.
    const FINE: f64 = 0.04;
    const N: usize = 240;
    let corner = at - DVec3::new(1., 0., 1.) * (FINE * N as f64 * 0.5);
    let mut dents = vec![0.; N * N];
    for (i, h) in dents.iter_mut().enumerate() {
        let x = corner.x + (i % N) as f64 * FINE;
        let z = corner.z + (i / N) as f64 * FINE;
        let c = tiles.cell(x, z);
        *h = ground.height(x, z) - f64::from(c.packed) + f64::from(c.loose);
    }
    let flat = ground.surface(at.x, at.z);
    let snow = |x: f64, z: f64| {
        let (i, k) = ((x - corner.x) / FINE, (z - corner.z) / FINE);
        if i >= 0. && k >= 0. && i < (N - 1) as f64 && k < (N - 1) as f64 {
            let (a, b) = (i as usize, k as usize);
            let (u, v) = (i.fract(), k.fract());
            let h = |a: usize, b: usize| dents[b * N + a];
            (h(a, b) * (1. - u) + h(a + 1, b) * u) * (1. - v)
                + (h(a, b + 1) * (1. - u) + h(a + 1, b + 1) * u) * v
        } else {
            flat.height + (x - at.x) * flat.dhdx + (z - at.z) * flat.dhdz
        }
    };
    let sun = DVec3::new(0.45, 0.8, 0.4).normalize();
    let ray = |n: usize, pixel: &mut [u8]| {
        let (px, py) = ((n % W) as f64 + 0.5, (n / W) as f64 + 0.5);
        let k = 0.30 / (H as f64 * 0.5);
        let d = (f + right * ((px - W as f64 * 0.5) * k) - up * ((py - H as f64 * 0.5) * k))
            .normalize();
        let body = |p: DVec3| {
            let mut best = (p.distance(middle) - reach, [0.; 3]);
            if best.0 < 0.4 {
                best.0 = f64::MAX;
                for &(a, b, r, c) in &limbs {
                    let g = capsule(p, a, b, r);
                    if g < best.0 {
                        best = (g, c);
                    }
                }
            }
            for o in &solid {
                let (g, c) = if o.kind == ObstacleKind::Rock {
                    (p.distance(o.position) - o.radius, [0.5, 0.48, 0.46])
                } else {
                    let top = o.position + DVec3::Y * o.height;
                    (capsule(p, o.position, top, o.radius), [0.42, 0.28, 0.18])
                };
                if g < best.0 {
                    best = (g, c);
                }
            }
            best
        };
        let mut t = 1.;
        let mut colour: Rgb = [0.62, 0.76, 0.92];
        for _ in 0..90 {
            let p = eye + d * t;
            let (g, c) = body(p);
            let above = p.y - snow(p.x, p.z);
            if g < 0.004 {
                let e = 0.004;
                let grad = DVec3::new(
                    body(p + DVec3::X * e).0 - g,
                    body(p + DVec3::Y * e).0 - g,
                    body(p + DVec3::Z * e).0 - g,
                );
                let light = 0.42 + 0.58 * grad.normalize_or(DVec3::Y).dot(sun).max(0.);
                colour = c.map(|v| v * light);
                break;
            }
            if above < 0.006 {
                let e = 0.06;
                let slope = DVec3::new(
                    snow(p.x - e, p.z) - snow(p.x + e, p.z),
                    2. * e,
                    snow(p.x, p.z - e) - snow(p.x, p.z + e),
                );
                let line = |v: f64| (v - v.round()).abs() < 0.012;
                let grid = if line(p.x) || line(p.z) { 0.86 } else { 1. };
                // Dark under the body, so that it can be seen to touch.
                let near = (body(p + DVec3::Y * 0.02).0 / 0.25).clamp(0.45, 1.);
                let light = (0.35 + 0.65 * slope.normalize().dot(sun).max(0.)) * grid * near;
                colour = [0.93, 0.96, 1.].map(|v| v * light);
                break;
            }
            t += g.min(above * 0.75).max(0.004);
            if t > 60. {
                break;
            }
        }
        for (o, v) in pixel.iter_mut().zip(colour) {
            *o = (v.clamp(0., 1.).powf(1. / 1.5) * 255.) as u8;
        }
    };
    const BAND: usize = H / 10;
    let mut out = vec![0; W * H * 3];
    std::thread::scope(|scope| {
        for (i, band) in out.chunks_mut(W * BAND * 3).enumerate() {
            let ray = &ray;
            scope.spawn(move || {
                for (n, pixel) in band.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                    ray(i * W * BAND + n, pixel);
                }
            });
        }
    });
    out
}

/// Pictures in rows, as a PPM file.
pub fn save(path: &str, cells: &[Vec<u8>], columns: usize) {
    let rows = cells.len().div_ceil(columns);
    let mut all = vec![255; W * columns * H * rows * 3];
    for (i, cell) in cells.iter().enumerate() {
        let (left, top) = (i % columns * W, i / columns * H);
        for (y, row) in cell.as_chunks::<{ W * 3 }>().0.iter().enumerate() {
            let at = ((top + y) * W * columns + left) * 3;
            all[at..at + W * 3].copy_from_slice(row);
            all[at] = 0;
        }
    }
    let mut file = std::fs::File::create(path).unwrap();
    writeln!(file, "P6 {} {} 255", W * columns, H * rows).unwrap();
    file.write_all(&all).unwrap();
}
