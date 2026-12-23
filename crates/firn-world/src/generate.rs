//! Construction is offline. Keep masks alongside the sculpt so placement,
//! grooming and the trail overlay agree even after loading a cache.
use crate::{M, Mountainside, N};
use firn_sim::math::{TAU, cos, lerp, sin, smoothstep as ease};
use serde::{Deserialize, Serialize};
use std::collections::BinaryHeap;

#[derive(Clone, Serialize, Deserialize)]
pub struct Mountain {
    face: Vec<(f64, f64)>,
    shoulder: Vec<(f64, f64)>,
    lines: Vec<Line>,
    pub drops: [(String, f64, f64); 6],
    bands: Vec<f64>,
    pub stamps: Vec<Stamp>,
}
#[derive(Clone, Serialize, Deserialize)]
struct Line {
    width: f64,
    relief: f64,
    path: Vec<(f64, f64)>,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub enum Stamp {
    Bowl(f64, f64, f64, f64, f64),
    Couloir(f64, f64, f64, f64, f64),
    Spines(f64, f64, f64, f64, f64),
    CliffBand(f64, f64, f64, f64, f64),
    WindLip(f64, f64, f64, f64, f64),
    Roller(f64, f64, f64, f64, f64),
    Pillows(f64, f64, f64, f64, f64),
    Piste(f64, f64, f64, f64, f64),
    CatTrack(f64, f64, f64, f64, f64),
    Flatten(f64, f64, f64, f64, f64),
    Raise(f64, f64, f64, f64, f64),
    Lower(f64, f64, f64, f64, f64),
    Smooth(f64, f64, f64, f64, f64),
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Relief {
    pub detail: f64,
    pub ridge: f64,
    pub rock: f64,
}
pub const GROOM: u8 = 1;
pub const CLEAR: u8 = 2;
pub const TRAIL: u8 = 4;

// Lattice value noise, rotated on successive octaves to hide the axes.
pub(crate) fn noise(seed: u64, x: f64, z: f64) -> f64 {
    let (a, b) = (x.floor(), z.floor());
    let at = |i: i64, j: i64| {
        let mut h = seed
            ^ (i as u64).wrapping_mul(0x9e3779b97f4a7c15)
            ^ (j as u64).wrapping_mul(0xd1b54a32d192ed03);
        h = (h ^ (h >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        h = (h ^ (h >> 27)).wrapping_mul(0x94d049bb133111eb);
        (h >> 32) as f64 / 2147483648.0 - 1.
    };
    let (i, j) = (a as i64, b as i64);
    let u = ease(0., 1., x - a);
    lerp(
        lerp(at(i, j), at(i + 1, j), u),
        lerp(at(i, j + 1), at(i + 1, j + 1), u),
        ease(0., 1., z - b),
    )
}

fn curve(knots: &[(f64, f64)], z: f64, swap: bool) -> f64 {
    let pt = |i: usize| {
        let (a, b) = knots[i];
        if swap { (b, a) } else { (a, b) }
    };
    let end = knots.len() - 1;
    let i = (1..end).find(|&k| pt(k).0 >= z).unwrap_or(end);
    let (a, h) = pt(i - 1);
    let (b, k) = pt(i);
    let (l, m) = pt(i.saturating_sub(2));
    let (r, s) = pt((i + 1).min(end));
    let t = ((z - a) / (b - a)).clamp(0., 1.);
    lerp(h, k, ease(0., 1., t))
        + (b - a) * t * (1. - t) * ((1. - t) * (k - m) / (b - l) - t * (s - h) / (r - a))
}

const C: usize = 401;
impl Mountain {
    pub fn parse(src: &str) -> Result<Self, String> {
        let m: Self = ron::from_str(src).map_err(|e| e.to_string())?;
        let valid = |p: &[(f64, f64)], swap: bool| {
            p.len() >= 2
                && p.windows(2).all(|w| {
                    if swap {
                        w[0].1 < w[1].1
                    } else {
                        w[0].0 < w[1].0
                    }
                })
        };
        if !valid(&m.face, false)
            || !valid(&m.shoulder, false)
            || m.lines
                .iter()
                .any(|l| l.width <= 0. || !valid(&l.path, true))
            || m.drops.iter().any(|(n, x, z)| {
                n.is_empty()
                    || n.len() > 128
                    || !(0.0..3200.).contains(x)
                    || !(0.0..3200.).contains(z)
            })
        {
            return Err("invalid mountain skeleton or drops".into());
        }
        Ok(m)
    }
    fn skeleton(&self, seed: u64, r: Relief) -> Vec<f32> {
        let mut h = Vec::with_capacity(C * C);
        for j in 0..C {
            let z = j as f64 * 8.;
            let face = curve(&self.face, z, false);
            let slope =
                (curve(&self.face, z - 8., false) - curve(&self.face, z + 8., false)).abs() / 16.;
            let shelf = curve(&self.shoulder, z, false);
            let lines: Vec<_> = self
                .lines
                .iter()
                .map(|l| (curve(&l.path, z, true), l.width, l.relief))
                .collect();
            for i in 0..C {
                let x = i as f64 * 8.;
                let warp = 75. * noise(seed, x / 340., z / 381.)
                    + 13. * noise(seed ^ 15, x / 97., z / 145.);
                let u = x + warp * ease(70., 430., z);
                let mut ridges = 0.;
                for &(mid, width, amp) in &lines {
                    let d = (u - mid) / width;
                    ridges += amp * libm::exp(-d * d);
                }
                let blend = ease(2260., 2740., x + warp * 0.45);
                let mut a = (u + 12. * noise(seed ^ 9, x / 52., z / 70.)) / 200.;
                let mut b = (z + 65. * noise(seed ^ 4, x / 240., z / 320.)) / 287.;
                let mut detail = 0.;
                for amp in [29., 13., 5.6, 2.35, 1.] {
                    let n = noise(seed ^ 17, a, b);
                    detail += amp * (0.35 - n.abs() + n * 0.56);
                    (a, b) = (1.74 * a - 1.02 * b, 1.02 * a + 1.74 * b);
                }
                let scale = ease(3180., 800., z) * (0.32 + 0.68 * ease(80., 435., z));
                let relief = r.ridge * ridges * scale
                    + detail * r.detail * (0.07 + 0.93 * scale) * (0.43 + 0.58 * slope);
                h.push((lerp(face, shelf, blend) + relief * (1. - 0.78 * blend)) as f32)
            }
        }
        erode(&mut h);
        h
    }

    pub fn generate_ground(&self, seed: u64, r: Relief) -> Mountainside {
        let coarse = self.skeleton(seed, r);
        let mut h = Vec::with_capacity(N * N);
        for j in 0..N {
            let z = j as f64 * 2.;
            let i0 = (j / 4).min(C - 2);
            let v = j as f64 / 4. - i0 as f64;
            let scale = 0.08 + ease(3180., 1280., z) * ease(75., 300., z);
            for i in 0..N {
                let x = i as f64 * 2.;
                let k = (i / 4).min(C - 2);
                let u = i as f64 / 4. - k as f64;
                let row = |l: usize| {
                    let a = &coarse[l * C..][..C];
                    crate::sample::cubic(
                        [
                            a[k.saturating_sub(1)],
                            a[k],
                            a[k + 1],
                            a[(k + 2).min(C - 1)],
                        ]
                        .map(f64::from),
                        u,
                    )
                    .0
                };
                let mut y = crate::sample::cubic(
                    [
                        row(i0.saturating_sub(1)),
                        row(i0),
                        row(i0 + 1),
                        row((i0 + 2).min(C - 1)),
                    ],
                    v,
                )
                .0;
                let warp = noise(seed ^ 48, x / 87., z / 118.);
                for &band in &self.bands {
                    let delta = y - band - 0.06 * x - 19. * warp;
                    if delta.abs() < 60. {
                        let hardness = ease(-0.2, 0.45, noise(seed ^ 71, x / 170., band / 96.));
                        y += r.rock
                            * hardness
                            * ease(60., 3., delta.abs())
                            * (ease(-1., 1., delta) - 0.5);
                    }
                }
                y += r.detail
                    * scale
                    * (0.64 * noise(seed ^ 45, (x + 22. * warp) / 17., (z + 12. * warp) / 24.)
                        + 0.43
                            * noise(
                                seed ^ 29,
                                (0.88 * x + 0.48 * z + 12. * warp) / 7.,
                                (0.88 * z - 0.48 * x) / 10.,
                            )
                        + 0.18
                            * noise(seed ^ 6, (0.8 * x + 0.6 * z) / 3., (0.8 * z - 0.6 * x) / 4.));
                h.push(y as f32)
            }
        }
        let mut mask = vec![0; M * M];
        for &stamp in &self.stamps {
            self.stamp(stamp, &mut h, &mut mask, seed)
        }
        drain(&mut h, N);
        Mountainside {
            ground: h,
            mask,
            seed,
            drops: self.drops.clone(),
        }
    }
    fn stamp(&self, stamp: Stamp, h: &mut [f32], mask: &mut [u8], seed: u64) {
        use Stamp::*;
        let (cx, cz, w, l, a) = match stamp {
            Bowl(x, z, w, l, a)
            | Couloir(x, z, w, l, a)
            | Spines(x, z, w, l, a)
            | CliffBand(x, z, w, l, a)
            | WindLip(x, z, w, l, a)
            | Roller(x, z, w, l, a)
            | Pillows(x, z, w, l, a)
            | Piste(x, z, w, l, a)
            | CatTrack(x, z, w, l, a)
            | Flatten(x, z, w, l, a)
            | Raise(x, z, w, l, a)
            | Lower(x, z, w, l, a)
            | Smooth(x, z, w, l, a) => (x, z, w, l, a),
        };
        let piste = matches!(stamp, Piste(..));
        let cat = matches!(stamp, CatTrack(..));
        let old = matches!(stamp, Smooth(..)).then(|| h.to_vec());
        let range =
            |c: f64, d: f64| ((c - d) * 0.5) as usize..=(((c + d) * 0.5) as usize).min(N - 1);
        let target = curve(&self.face, cz, false);
        let pitch = ((curve(&self.face, cz - l, false) - curve(&self.face, cz + l, false))
            / (2. * l))
            .clamp(0.03, 0.32);
        let mut track = Vec::new();
        if cat {
            // Locate a gently descending contour, then round off tight hairpins.
            for i in 0..N {
                let elev = target - a * (i as f64 * 2. - cx);
                let mut z = cz;
                for j in range(cz, 420.) {
                    if (h[j * N + i] as f64) <= elev {
                        z = (j * 2) as f64;
                        break;
                    }
                }
                track.push(z)
            }
            for _ in 0..3 {
                let raw = track.clone();
                for (i, p) in track.iter_mut().enumerate() {
                    let section = &raw[i.saturating_sub(10)..(i + 11).min(N)];
                    *p = section.iter().sum::<f64>() / section.len() as f64;
                }
            }
        }
        for j in range(
            cz,
            if piste {
                3200.
            } else if cat {
                520.
            } else {
                1.4 * l + 24.
            },
        ) {
            let z = j as f64 * 2.;
            let dz = z - cz;
            let v = dz / l;
            let shelf = curve(&self.shoulder, z, false);
            let phase = TAU * v + 0.58 * sin(3.6 * v);
            let turn = 0.81 * sin(phase) + 0.19 * sin(2.8 * v);
            let tangent =
                a / l * (0.81 * cos(phase) * (TAU + 2.088 * cos(3.6 * v)) + 0.532 * cos(2.8 * v));
            for i in range(cx, if piste { a.abs() + 105. } else { w + 40. }) {
                let x = i as f64 * 2.;
                let dx = x - cx;
                let u = dx / w;
                let index = j * N + i;
                let mut y = h[index] as f64;
                let mut flags = 0;
                let fade = (1. - u * u - v * v).max(0.).powi(2);
                match stamp {
                    Bowl(..) => {
                        // Parabolic cirque floor. Leave some of the eroded bed
                        // visible, particularly around the side walls.
                        let floor =
                            target - 1.4 * a + a * 1.9 * u * u - 0.66 * dz + 0.00021 * dz * dz;
                        y = lerp(
                            y,
                            floor,
                            0.84 * ease(1., 0.22, u.abs()) * ease(1., 0.53, v.abs()),
                        )
                    }
                    Lower(..) => y -= a * fade,
                    Raise(..) | Roller(..) => y += a * fade,
                    // Level across the hill, retaining a draining grade down it.
                    Flatten(..) => y = lerp(y, target - pitch * dz, fade * a),
                    Smooth(..) if fade > 0. => {
                        let grid = old.as_ref().unwrap();
                        let mut sum = 0.;
                        for b in -3..=3 {
                            for d in -3..=3 {
                                sum += grid[j.saturating_add_signed(b).min(N - 1) * N
                                    + i.saturating_add_signed(d).min(N - 1)]
                                    as f64;
                            }
                        }
                        y = lerp(y, sum / 49., a * fade)
                    }
                    Smooth(..) => (),
                    Couloir(..) => {
                        let d = (dx - 19. * sin(2.1 * v) - 6. * sin(6. * v)) / w;
                        let throat = ease(1., 0.24, d.abs()) * ease(1.32, 0.37, v.abs());
                        // Steepen the entrance and feather out into a broad fan.
                        let incision = 0.04 + 1.28 * ease(-0.65, 0.16, v);
                        y -= a * throat * incision;
                        if d.abs() < 1.2 && v.abs() < 1. {
                            flags = CLEAR
                        }
                    }
                    CliffBand(..) => {
                        let lip = dz - 9. * sin(6. * u) - 5. * noise(seed, x / 33., cz);
                        let gap = ease(0.06, 0.19, (u + 0.24).abs());
                        y -= a
                            * gap
                            * ease(1., 0.78, u.abs())
                            * ease(-1.5, 1.5, lip)
                            * ease(l, 9., lip)
                    }
                    Spines(..) => {
                        let f = dx / (47. + 12. * v)
                            + 0.42 * sin(4. * v)
                            + 0.11 * sin(9. * v + u)
                            + 0.31 * noise(seed, x / 97., z / 114.);
                        let strength = 0.8 + 0.37 * noise(seed ^ 10, x / 48., z / 158.);
                        y += a
                            * strength
                            * ease(1., 0.48, u.abs())
                            * ease(1., 0.5, v.abs())
                            * (0.5 - (0.5 + 0.5 * cos(TAU * f)).sqrt())
                    }
                    WindLip(..) => y += a * fade * ease(0.23, -0.08, v),
                    Pillows(..) => {
                        let p = (dx + 5. * sin(dz / 7.)) / 16.;
                        let q = (dz + 3. * sin(dx / 6.)) / 14.;
                        let cap =
                            (1. - 5. * ((p - p.round()).powi(2) + (q - q.round()).powi(2))).max(0.);
                        y += a
                            * cap
                            * ease(1., 0.42, v.abs())
                            * ease(1., 0.52, u.abs())
                            * (0.75 + 0.35 * noise(seed, p, q))
                    }
                    CatTrack(..) => {
                        let d = z - track[i];
                        let centre = target - a * dx;
                        y = lerp(
                            y,
                            centre - 0.025 * d,
                            ease(1., 0.92, u.abs()) * ease(l + 32., l, d.abs()),
                        );
                        if u.abs() < 1. && d.abs() < l + 5. {
                            flags = CLEAR;
                            if d.abs() <= l {
                                flags |= GROOM
                            }
                        }
                    }
                    Piste(..) => {
                        let offset = dx - a * turn;
                        let d = offset / (1. + tangent * tangent).sqrt();
                        let mut grade = shelf
                            + offset * (-0.37 * tangent / (1. + tangent * tangent) + 0.075 * turn);
                        for mid in [610., 699., 1690., 1748., 2460.] {
                            grade += 1.32 * ease(25., 0., (z - mid).abs());
                        }
                        y = lerp(y, grade, ease(81., w + 4., d.abs()));
                        if d.abs() < w + 9. {
                            flags = CLEAR;
                            if d.abs() <= w {
                                flags |= GROOM | TRAIL
                            }
                        }
                    }
                }
                h[index] = y as f32;
                if i % 2 == 0 && j % 2 == 0 {
                    mask[j / 2 * M + i / 2] |= flags;
                }
            }
        }
    }
}

pub(crate) fn downstream(h: &[f32], n: usize, i: usize) -> (usize, f32) {
    let mut best = (i, 0.);
    if i < n || i >= n * (n - 1) || i.is_multiple_of(n) || i % n == n - 1 {
        return best;
    }
    for base in [i - n, i, i + n] {
        for j in base - 1..=base + 1 {
            let grade = (h[i] - h[j])
                * if base == i || j == base {
                    1.
                } else {
                    std::f32::consts::FRAC_1_SQRT_2
                };
            if grade > best.1 {
                best = (j, grade)
            }
        }
    }
    best
}
pub(crate) fn flow(h: &[f32], n: usize) -> Vec<f32> {
    let mut order: Vec<_> = (0..h.len()).collect();
    order.sort_unstable_by(|&i, &j| h[j].total_cmp(&h[i]));
    let mut water = vec![1.; h.len()];
    for i in order {
        let (j, _) = downstream(h, n, i);
        if j != i {
            water[j] += water[i]
        }
    }
    water
}
fn erode(h: &mut [f32]) {
    for _ in 0..7 {
        drain(h, C);
        let water = flow(h, C);
        let mut next = h.to_vec();
        for i in 0..h.len() {
            let (j, dy) = downstream(h, C, i);
            if i == j {
                continue;
            }
            let cut = (0.005 * water[i].sqrt()).min(0.066) * dy;
            let slip = 0.22 * (dy - 6.4).max(0.);
            next[i] -= cut + slip;
            next[j] += slip + cut * 0.16;
        }
        h.copy_from_slice(&next)
    }
    drain(h, C);
}

// Priority flood from the open boundary. One representable step guarantees
// strict descent even on the filled flats of a long, narrow basin.
pub(crate) fn drain(h: &mut [f32], n: usize) {
    let mut seen = vec![false; h.len()];
    let mut q = BinaryHeap::new();
    let key = |v: f32| {
        let b = v.to_bits();
        if v.is_sign_negative() {
            b
        } else {
            (!b) & 0x7fffffff
        }
    };
    for i in 0..h.len() {
        if i < n || i >= n * (n - 1) || i.is_multiple_of(n) || i % n == n - 1 {
            q.push((key(h[i]), i));
            seen[i] = true
        }
    }
    while let Some((_, i)) = q.pop() {
        for z in (i / n).saturating_sub(1)..=(i / n + 1).min(n - 1) {
            for x in (i % n).saturating_sub(1)..=(i % n + 1).min(n - 1) {
                let j = z * n + x;
                if !seen[j] {
                    seen[j] = true;
                    h[j] = h[j].max(h[i].next_up());
                    q.push((key(h[j]), j))
                }
            }
        }
    }
}
