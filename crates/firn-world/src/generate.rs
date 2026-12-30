//! Construction is offline. Keep masks alongside the sculpt so placement,
//! grooming and the trail overlay agree even after loading a cache.
mod freefall;
pub(crate) mod kilometre;

use crate::park::{Park, Plan};
use crate::{
    Mountain, Mountainside,
    mountain::{Ground, POST, Ridge, Wear, metres},
};
use firn_sim::math::{cos, exp, hypot, hypotf, lerp, sin, smoothstep as ease, tan};
use firn_sim::transition::Shape;
use serde::{Deserialize, Serialize};
use std::{collections::BinaryHeap, sync::Arc};

/// The graded floor of the first metres after a start.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Entry {
    pub width: f64,
    pub bank: f64,
    /// Keep a shaped park approach and its landings smooth in every snowpack.
    #[serde(default)]
    pub groomed: bool,
    pub profile: Vec<(f64, f64)>,
}

/// The way down from the end of an entry to the valley.
#[derive(Clone, Copy, Serialize, Deserialize)]
pub(crate) struct Run {
    /// Half width of the skied floor, m. The banks blend out over as much again.
    pub width: f64,
    /// Rise of the floor at its edge, m.
    pub bank: f64,
    /// How far along the line bumps and steps are evened out, m.
    pub even: f64,
    /// Whether the floor is a groomed piste.
    #[serde(default)]
    pub groomed: bool,
    /// How far to each side there are no trees and rocks, m. A little more than
    /// the floor if left out.
    #[serde(default)]
    pub clear: Option<f64>,
    /// Gentlest and steepest fall along the line, degrees. The hill is cut and
    /// filled in equal parts where it falls less or more.
    #[serde(default)]
    pub pitch: Option<(f64, f64)>,
    /// A wider opening: half width and bank at the start, m, and how far down the
    /// line it has narrowed to the rest. Nothing stands within 1.6 half widths there.
    #[serde(default)]
    pub mouth: Option<(f64, f64, f64)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Lip {
    /// Curves upward and throws the skier.
    Kicker,
    /// Level with the hill, then falls away.
    Drop,
    /// Steep backcountry booter with a punchy transition and long landing apron.
    Boot,
    /// Angled wind-sculpted hip with a diagonal crest and side-flared landing.
    Hip,
}

/// Somewhere to leave the ground, beside the middle of a line so that there is
/// always a way past.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Jump {
    /// Index of the line of descent, and how far down it the lip is, m.
    pub line: usize,
    pub at: usize,
    /// Metres from the line to the middle of the lip, + left of a skier.
    pub side: f64,
    /// Half width, m.
    pub width: f64,
    /// Height of the lip over the hill, m.
    pub height: f64,
    /// Length of the way up to it, m.
    pub ramp: f64,
    pub lip: Lip,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Line {
    pub width: f64,
    pub relief: f64,
    pub path: Vec<(f64, f64)>,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub enum Stamp {
    Bowl(f64, f64, f64, f64, f64),
    Couloir(f64, f64, f64, f64, f64),
    Gully(f64, f64, f64, f64, f64),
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
/// Shaped and packed by hand, so that loose snow does not round it off.
pub const BUILT: u8 = 8;
/// Shaped by the wind, so that new snow keeps its edges.
pub const CARVED: u8 = 16;

/// Land being shaped: heights every 2 m and a mask every 4 m, with the posts
/// along each side.
struct Grid {
    h: Vec<f32>,
    mask: Vec<u8>,
    n: usize,
    m: usize,
}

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

pub(crate) fn curve(knots: &[(f64, f64)], z: f64, swap: bool) -> f64 {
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

impl Ridge {
    /// Heights of the bare land at every `POST`. Drawn for a square of 3.2 km and
    /// stretched for others.
    fn skeleton(&self, side: usize, seed: u64, r: Relief) -> Vec<f32> {
        let k = ((side - 1) * POST) as f64 / 3200.;
        let summit = self.face[0].1;
        let mut h = Vec::with_capacity(side * side);
        for j in 0..side {
            let z = j as f64 * 8.;
            let bench = self.piste_x(z);
            let lines: Vec<_> = self
                .lines
                .iter()
                .map(|l| (curve(&l.path, z, true), l.width, l.relief))
                .collect();
            for i in 0..side {
                let x = i as f64 * 8.;
                let warp = 58. * noise(seed, x / 305., z / 389.)
                    + 17. * noise(seed ^ 15, x / 98., z / 152.);
                let crest =
                    curve(&self.crest, x, false) + 11. * noise(seed ^ 32, x / 89., z / 124.);
                let d = z - crest;
                let crown = curve(&self.crown, x, false);
                let chain = d + ease(0., 910. * k, d) * (crest - 300. * k);
                let base = if d < 0. {
                    crown + 0.70 * d
                } else {
                    curve(&self.face, chain, false) + (crown - summit) * ease(1150. * k, 0., d)
                };
                let mut ribs = 0.;
                for &(mid, width, amp) in &lines {
                    let t = (x + warp - mid) / width;
                    let profile = if amp > 0. {
                        exp(-1.58 * (t * t + 0.003).sqrt())
                    } else {
                        exp(-t * t)
                    };
                    ribs += amp * profile
                }
                let mut a = (x + warp) / 170.;
                let mut b = (z + 77. * noise(seed ^ 4, x / 249., z / 344.)) / 268.;
                let mut detail = 0.;
                for amp in [20., 9., 4., 1.95, 0.9] {
                    let n = noise(seed ^ 17, a, b);
                    detail += amp * (0.36 - n.abs() + 0.4 * n);
                    (a, b) = (1.74 * a - 1.02 * b, 1.02 * a + 1.74 * b);
                }
                let fade = ease(2950. * k, 1130. * k, z);
                let relief = r.ridge * ribs * ease(0., 380. * k, d) * fade;
                let rough = detail * r.detail * (0.15 + 0.58 * fade);
                let edge = 0.47
                    * ((x - 2990. * k).max(0.) + (140. * k - x).max(0.))
                    * ease(2300. * k, 400. * k, z);
                let shelf = curve(&self.shoulder, z, false);
                let blend = ease(2250. * k, bench - 40., x + 0.23 * warp);
                let east = shelf
                    + 0.065 * (x - bench)
                    + 21.
                        * noise(seed ^ 5, x / 221., z / 293.)
                        * ease(10., 210., (x - bench).abs());
                let y = lerp(base + relief, east, blend)
                    + rough
                        * (1. - 0.38 * blend)
                        * (0.15 + 0.85 * ease(0., 150., (x - bench).abs()))
                    - edge;
                // The river drains west. A low opposite bank closes the valley.
                let river = 3060. * k + 42. * sin(x / 345.) + 31. * noise(seed, x / 280., 3.);
                let bench_height = self.valley
                    + 0.006 * x
                    + 0.23 * (z - river - 31.).max(0.)
                    + 0.09 * (river - z).max(0.);
                h.push(lerp(
                    y,
                    bench_height,
                    ease(2730. * k, river, z) * ease(46., 311., (x - bench).abs()),
                ) as f32)
            }
        }
        h
    }
}

/// Shares of the time it takes to shape the ground, for a progress bar.
const ERODED: f32 = 0.15;
const DETAILED: f32 = 0.25;

impl Mountain {
    /// Builds the bare ground. `r` sets the strength of the invented detail.
    /// The posts of a park for everything that reads the 2 m ground.
    fn lay_lanes(self: &Arc<Self>, plan: &Plan) -> Mountainside {
        let park = Park::build(plan, self.size, self.heights, self.seed);
        let (n, m) = (self.size / 2 + 1, self.size / 4 + 1);
        let at = |k: usize, n: usize, step: f64| ((k % n) as f64 * step, (k / n) as f64 * step);
        Mountainside {
            mountain: self.clone(),
            ground: (0..n * n)
                .map(|k| at(k, n, 2.))
                .map(|(x, z)| park.surface(x, z).height as f32)
                .collect(),
            mask: (0..m * m)
                .map(|k| at(k, m, 4.))
                .map(|(x, z)| {
                    let mut flags = park.mask(x);
                    for shape in &self.curved.list {
                        if shape.covers(x, z, 6.) {
                            flags |= GROOM | CLEAR | TRAIL | BUILT;
                        } else if shape.covers(x, z, 14.) {
                            flags |= CLEAR;
                        }
                    }
                    flags
                })
                .collect(),
            park: Some(Box::new(park)),
        }
    }

    pub fn generate_ground(self: &Arc<Self>, r: Relief) -> Mountainside {
        self.shape(r, &|_| {})
    }
    /// The same, and tells how far it is, up to 1.
    pub(crate) fn shape(self: &Arc<Self>, r: Relief, tell: &dyn Fn(f32)) -> Mountainside {
        let seed = self.seed;
        let (n, m, c) = (self.size / 2 + 1, self.size / 4 + 1, self.size / POST + 1);
        let (mut coarse, wear) = match &self.ground {
            Ground::Ridge(ridge) => (ridge.skeleton(c, seed, r), Wear { rain: 5, slides: 4 }),
            Ground::Stored(wear) => (self.stored(c), *wear),
            Ground::Slope(points) => {
                let row = |j: usize| curve(points, (j * POST) as f64, false) as f32;
                let rows = (0..c * c).map(|k| row(k / c)).collect();
                (rows, Wear { rain: 0, slides: 0 })
            }
            Ground::Lanes(plan) => return self.lay_lanes(plan),
        };
        erode(&mut coarse, c, wear);
        tell(ERODED);
        // Toward the river of a ridge the ground calms down.
        let stretch = self.size as f64 / 3200.;
        let calm = |z| match self.ground {
            Ground::Ridge(_) => ease(3090. * stretch, 2540. * stretch, z),
            _ => 1.,
        };
        let mut h = Vec::with_capacity(n * n);
        for j in 0..n {
            let z = j as f64 * 2.;
            tell(ERODED + (DETAILED - ERODED) * j as f32 / n as f32);
            let i0 = (j / 4).min(c - 2);
            let v = j as f64 / 4. - i0 as f64;

            for i in 0..n {
                let x = i as f64 * 2.;
                let k = (i / 4).min(c - 2);
                let u = i as f64 / 4. - k as f64;
                let row = |l: usize| {
                    let a = &coarse[l * c..][..c];
                    crate::sample::cubic(
                        [
                            a[k.saturating_sub(1)],
                            a[k],
                            a[k + 1],
                            a[(k + 2).min(c - 1)],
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
                        row((i0 + 2).min(c - 1)),
                    ],
                    v,
                )
                .0;
                let warp = noise(seed ^ 48, x / 87., z / 118.);
                let slope = ((row(i0 + 1) - row(i0)).powi(2)
                    + ((coarse[i0 * c + (k + 1)] - coarse[i0 * c + k]) as f64).powi(2))
                .sqrt()
                    / 8.;
                let crag = ease(0.58, 1.04, slope);
                let scale = calm(z) * (0.14 + 1.62 * crag + 0.47 * ease(0., 0.78, warp));
                for &band in &self.bands {
                    let delta = y - band - 0.06 * x - 19. * warp;
                    if delta.abs() < 60. {
                        let hardness = ease(-0.2, 0.45, noise(seed ^ 71, x / 170., band / 96.));
                        y += crag
                            * r.rock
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
        let mut land = Grid {
            h,
            mask: vec![0; m * m],
            n,
            m,
        };
        for &stamp in &self.stamps {
            self.stamp(stamp, &mut land, seed)
        }
        fracture_rock(&mut land.h, n, seed, r);
        // Freefall supplies the raw banks. Grade the neighboring pistes over
        // them so the last bank does not rise across Ptarmigan's approach.
        if self.id == crate::HOME
            && let Some(drop) = self.drops.get(17).filter(|d| d.name == "Freefall")
        {
            freefall::sculpt(&mut land, drop, self.seed);
        }
        for drop in &self.drops {
            if let Some(entry) = &drop.entry {
                entry.sculpt(&mut land, drop.at, drop.line[0], seed);
            }
        }
        for (i, drop) in self.drops.iter().enumerate() {
            tell(DETAILED + (1. - DETAILED) * i as f32 / self.drops.len() as f32);
            if let Some(run) = &drop.run {
                let entry = drop.entry.as_ref();
                let from = entry.map_or(0., |e| e.profile[e.profile.len() - 2].0);
                let path: Vec<_> = std::iter::once(drop.at).chain(self.route(i)).collect();
                run.sculpt(&mut land, &path, from);
            }
        }
        for way in &self.ways {
            let path: Vec<_> = metres(way.path[0], &way.path).collect();
            way.run.sculpt(&mut land, &path, 0.);
        }
        let scape = &mut crate::shapes::Snowscape {
            h: &mut land.h,
            mask: &mut land.mask,
            n,
        };
        crate::shapes::sculpt(self, scape);
        for jump in &self.jumps {
            jump.sculpt(&mut land, self.lip(jump));
        }
        drain(&mut land.h, n);
        // Last, as the grid under a pipe is level with its deck and would look like
        // a dam across the way in.
        for shape in &self.curved.list {
            bed(&mut land, shape);
        }
        // The surveyed speed chute has its final grade after the general
        // drainage pass. Its local cut must not regrade the surrounding runs.
        if self.id == crate::HOME
            && let Some(drop) = self
                .drops
                .get(kilometre::DROP)
                .filter(|d| kilometre::is_drop(d))
        {
            kilometre::sculpt(&mut land, drop);
        }
        Mountainside {
            mountain: self.clone(),
            ground: land.h,
            mask: land.mask,
            park: None,
        }
    }
    fn stamp(&self, stamp: Stamp, land: &mut Grid, seed: u64) {
        use Stamp::*;
        let Grid { h, mask, n, m } = land;
        let (n, m) = (*n, *m);
        let (cx, cz, w, l, a) = match stamp {
            Bowl(x, z, w, l, a)
            | Couloir(x, z, w, l, a)
            | Gully(x, z, w, l, a)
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
            |c: f64, d: f64| ((c - d) * 0.5) as usize..=(((c + d) * 0.5) as usize).min(n - 1);
        // The land the stamp is made to fit: the face of a ridge, or what is there.
        let height = |z: f64, from_crest: f64| match &self.ground {
            Ground::Ridge(ridge) => curve(&ridge.face, z - from_crest, false),
            _ => (crate::weights(cx, z, 2., n).iter())
                .map(|&(k, w)| h[k] as f64 * w)
                .sum(),
        };
        let target = height(cz, 300.);
        let pitch = ((height(cz - l, 0.) - height(cz + l, 0.)) / (2. * l)).clamp(0.03, 0.32);
        if matches!(stamp, Pillows(..)) {
            pillows(h, n, seed, cx, cz, w, l, a);
            return;
        }
        let mut track = Vec::new();
        if cat {
            // Locate a gently descending contour, then round off tight hairpins.
            for i in 0..n {
                let elev = target - a * (i as f64 * 2. - cx);
                let mut z = cz;
                for j in range(cz, 420.) {
                    if (h[j * n + i] as f64) <= elev {
                        z = (j * 2) as f64;
                        break;
                    }
                }
                track.push(z)
            }
            for _ in 0..3 {
                let raw = track.clone();
                for (i, p) in track.iter_mut().enumerate() {
                    let section = &raw[i.saturating_sub(10)..(i + 11).min(n)];
                    *p = section.iter().sum::<f64>() / section.len() as f64;
                }
            }
        }
        for j in range(
            cz,
            if piste {
                self.size as f64
            } else if cat {
                520.
            } else {
                1.4 * l + 24.
            },
        ) {
            let z = j as f64 * 2.;
            let dz = z - cz;
            let v = dz / l;
            let bench = |z| self.piste_x(z).unwrap_or(cx);
            let shelf = match &self.ground {
                Ground::Ridge(ridge) => curve(&ridge.shoulder, z, false),
                _ => target,
            };
            let turn = (bench(z) - cx) / 138.;
            let tangent = (bench(z + 1.) - bench(z - 1.)) * 0.5;
            for i in range(cx, if piste { 414. } else { 1.5 * w + 85. }) {
                let x = i as f64 * 2.;
                let dx = x - cx;
                let u = dx / w;
                let index = j * n + i;
                let mut y = h[index] as f64;
                let mut flags = 0;
                let fade = (1. - u * u - v * v).max(0.).powi(2);
                match stamp {
                    Bowl(..) => {
                        // Sweep a graded floor around a curved headwall. The end
                        // moraine breaks into two banks at the spillway.
                        let skew = 0.15 * sin(v * 3. + cx) + 0.048 * noise(seed, z / 126., cx);
                        let scour = noise(seed ^ 67, x / 120., z / 191.)
                            + 0.3 * noise(seed, x / 41., z / 54.);
                        let side = (u - skew).abs();
                        let arc = v - (0.28 + 0.095 * cos(cx) + 0.08 * u) * side * side;
                        let depth = arc * l;
                        let bank = side.powi(2) * a * 1.07;
                        let wall = 0.58 * (-depth - 0.48 * l).max(0.).powi(2) / (0.56 * l);
                        let toe = 0.35 * depth.max(0.).powi(2) / (1.52 * l);
                        let moraine = 7.
                            * ease(0.22, 0., (arc - 0.77).abs())
                            * ease(0.06, 0.37, (u + 0.18).abs());
                        let bed = target - 1.23 * a - 0.674 * depth + wall + toe + bank + moraine;
                        let rim =
                            (0.92 * side.powi(2) + (-arc).max(0.).powi(2)) * (1. + 0.18 * scour);
                        let weight = ease(1.22, 0.55, rim) * ease(1.25, 0.38, arc);
                        let lip =
                            a * 0.28 * ease(0.23, 0., (rim - 0.94).abs()) * ease(0.52, -0.45, arc);
                        y = lerp(y, bed, weight * (0.91 - 0.19 * ease(0.33, 0.95, rim))) + lip;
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
                                sum += grid[j.saturating_add_signed(b).min(n - 1) * n
                                    + i.saturating_add_signed(d).min(n - 1)]
                                    as f64;
                            }
                        }
                        y = lerp(y, sum / 49., a * fade)
                    }
                    Smooth(..) => (),
                    Couloir(..) => {
                        let bend = if cx > 1600. {
                            26. * (ease(-0.39, 0.19, v) - 0.5) - 11. * ease(0.23, 0.7, v)
                        } else {
                            0.
                        };
                        let d = dx - 19. * sin(2.1 * v) - 6. * sin(6. * v) - bend;
                        let fan = ease(0.15, 1., v);
                        let width = 8. + 1.9 * sin(6.3 * v) + fan * 54.;
                        let along = ease(-1.12, -0.74, v) * ease(1.25, 0.57, v);
                        let slot = (d.abs() - width).max(0.);
                        let rock = a
                            * (0.93 + 0.18 * noise(seed, x / 26., z / 36.))
                            * ease(0., 12., slot)
                            * (1. - fan);
                        let notch = 3.5 * ease(0.09, 0., (v + 0.86).abs()) * ease(16., 4., d.abs());
                        let bed = target - a - 0.941 * dz
                            + 0.00154 * dz.max(0.).powi(2)
                            + rock
                            + notch
                            + 0.007 * d.clamp(-width, width).powi(2);
                        y = lerp(y, bed, along * ease(w + 12., 10., slot) * 0.966);
                        if slot < 15. && v.abs() < 1.2 {
                            flags = CLEAR
                        }
                    }
                    Gully(..) => {
                        let d = (dx - 37. * sin(3. * v) - 12. * sin(6.5 * v)) / w;
                        y -= a * ease(1., 0.58, v.abs()) * (1. - d * d).max(0.).powi(2);
                        if d.abs() < 0.63 && v.abs() < 1. {
                            flags = CLEAR
                        }
                    }
                    CliffBand(..) => {
                        let fracture = noise(seed, x / 37., cz / 34.);
                        let lip = dz
                            - 26. * sin(4.2 * u)
                            - 11. * fracture
                            - 3. * noise(seed ^ 7, x / 9., cz);
                        let gap =
                            ease(0.04, 0.17, (u + 0.27).abs()) * ease(0.02, 0.13, (u - 0.49).abs());
                        let height = a * (0.8 + 0.24 * fracture) * gap * ease(1., 0.79, u.abs());
                        let apron = 0.32 * ease(0.49, 0., (lip / l - 0.38).abs());
                        y +=
                            height * (0.43 - ease(-2.8, 2.8, lip) + apron) * ease(l, 7., lip.abs());
                    }
                    Spines(..) => {
                        let t = (v + 1.) * 0.5;
                        let drift = 16. * sin(v * 4.)
                            + 17. * noise(seed, x / 119., z / 165.)
                            + 5. * noise(seed ^ 77, x / 40., z / 78.);
                        let mut crest = 0f64;
                        for k in -4..=4 {
                            let b = k as f64;
                            let mid = (b * 46. + 12. * sin(4.9 * b)) * (1. - 0.62 * t)
                                + drift
                                + 18. * sin(2.5 * t + b);
                            let split = ease(0.73, 0.28, t + 0.21 * cos(b * 3.));
                            let branch = 0.85 + 0.15 * sin(b * 2.3);
                            let mid = mid + 9. * sin(6. * t + 1.7 * b);
                            let rib = |d: f64| (1. - d.abs() / 26.).max(0.).powi(3);
                            crest = crest
                                .max((branch * (0.80 + 0.2 * cos(b * 4. + t * 6.))) * rib(dx - mid))
                                .max(0.88 * split * rib(dx - mid - 36. * split));
                        }
                        y += a * crest * ease(1., 0.64, v.abs()) * ease(1., 0.73, u.abs());
                    }
                    WindLip(..) => y += a * fade * ease(0.23, -0.08, v),
                    Pillows(..) => unreachable!(),
                    CatTrack(..) => {
                        let d = z - track[i];
                        let centre = target - a * dx;
                        y = lerp(
                            y,
                            centre - 0.025 * d,
                            ease(1., 0.92, u.abs()) * ease(l + 22., l, d.abs()),
                        );
                        if u.abs() < 1. && d.abs() < l + 5. {
                            flags = CLEAR;
                            if d.abs() <= l {
                                flags |= GROOM
                            }
                        }
                    }
                    Piste(..) => {
                        let offset = x - bench(z);
                        let d = offset / (1. + tangent * tangent).sqrt();
                        let mut grade = shelf
                            + offset * (-0.37 * tangent / (1. + tangent * tangent) + a * turn);
                        for mid in [610., 699., 1690., 1748., 2460.] {
                            grade += 1.32 * ease(25., 0., (z - mid).abs());
                        }
                        y = lerp(y, grade, ease(l, w + 4., d.abs()) * ease(0., cz - 4., z));
                        if z >= cz - 4. && d.abs() < w + 9. {
                            flags = CLEAR;
                            if d.abs() <= w {
                                flags |= GROOM | TRAIL
                            }
                        }
                    }
                }
                h[index] = y as f32;
                if i % 2 == 0 && j % 2 == 0 {
                    mask[j / 2 * m + i / 2] |= flags;
                }
            }
        }
    }
}

/// Prepares the grid for a curved wall that will lie over it: level with its deck,
/// firm, groomed and free of trees.
fn bed(land: &mut Grid, shape: &Shape) {
    let Grid { h, mask, n, m } = land;
    for j in 0..*n {
        for i in 0..*n {
            let (x, z) = (i as f64 * 2., j as f64 * 2.);
            let k = j * *n + i;
            if let Some((y, _)) = shape.bed(x, z, h[k] as f64) {
                h[k] = y as f32;
            }
            if i % 2 == 0 && j % 2 == 0 {
                let flags = if shape.covers(x, z, 6.) {
                    GROOM | CLEAR | TRAIL | BUILT
                } else if shape.covers(x, z, 14.) {
                    CLEAR
                } else {
                    0
                };
                mask[j / 2 * *m + i / 2] |= flags;
            }
        }
    }
}

impl Entry {
    // Grade along the first bearing. Join the surrounding banks across
    // the slope and return to the natural bed over the last segment.
    fn sculpt(&self, land: &mut Grid, (x, z): (f64, f64), (u, v): (f64, f64), seed: u64) {
        let Grid { h, mask, n, m } = land;
        let (n, m) = (*n, *m);
        let length = hypot(u - x, v - z);
        let (dx, dz) = ((u - x) / length, (v - z) / length);
        let p = &self.profile;
        let start = p[0].0;
        let end = p[p.len() - 1].0;
        let blend = p[p.len() - 2].0;
        let w = self.width;
        let flags = if self.groomed {
            CLEAR | GROOM | TRAIL | BUILT
        } else {
            CLEAR
        };
        let range = |centre: f64, direction: f64| {
            let a = centre + start * direction;
            let b = centre + end * direction;
            ((a.min(b) - 2. * w) * 0.5) as usize..=(((a.max(b) + 2. * w) * 0.5) as usize).min(n - 1)
        };
        for j in range(z, dz) {
            let b = j as f64 * 2. - z;
            for i in range(x, dx) {
                let a = i as f64 * 2. - x;
                let run = a * dx + b * dz;
                let side = (a * dz - b * dx) / w;
                let weight = ease(start, 0.2 * start, run)
                    * ease(end, blend, run)
                    * ease(2., 1., side.abs());
                if weight > 0. {
                    // Round off the bank beyond the edge of the floor.
                    let bank = side * side - 2. * (side.abs() - 1.).max(0.).powi(2);
                    let (rise, drift) = if self.groomed {
                        (self.bank, 0.)
                    } else {
                        let uneven = noise(seed, (x + a) / 70., (z + b) / 96.);
                        let swell = noise(seed, (x + a) / 39., (z + b) / 46.);
                        (self.bank * (1. + 0.18 * uneven), 0.35 * swell)
                    };
                    let bed = curve(p, run, false) + rise * bank + drift;
                    let k = j * n + i;
                    h[k] = lerp(h[k] as f64, bed, weight) as f32;
                    if i % 2 == 0 && j % 2 == 0 && side.abs() <= 1. && run >= 0. {
                        mask[j / 2 * m + i / 2] |= flags;
                    }
                }
            }
        }
    }
}

impl Jump {
    /// Raises the snow to a lip with a landing below it, steeper than the hill,
    /// so that the skier comes down along the snow and not onto it.
    fn sculpt(&self, land: &mut Grid, (at, d): ((f64, f64), (f64, f64))) {
        let Grid { h, mask, n, m } = land;
        let (n, m) = (*n, *m);
        let (face, landing, length) = match self.lip {
            Lip::Kicker => (3., 0.25, 30.),
            Lip::Drop => (3., 0.5, 34.),
            Lip::Boot => (2.6, 0.36, 38.),
            Lip::Hip => (2.8, 0.32, 34.),
        };
        let reach = 70. + 2. * self.width;
        let posts = |c: f64| {
            ((c - reach) * 0.5).max(0.) as usize..=(((c + reach) * 0.5) as usize).min(n - 1)
        };
        let skew_dir = if self.side < 0. { -1. } else { 1. };
        for j in posts(at.1) {
            for i in posts(at.0) {
                let (a, b) = (i as f64 * 2. - at.0, j as f64 * 2. - at.1);
                let raw_run = a * d.0 + b * d.1;
                let across = a * d.1 - b * d.0;
                let run = if self.lip == Lip::Hip {
                    raw_run + 0.26 * across * skew_dir
                } else {
                    raw_run
                };
                let side = across.abs() / self.width;
                let up = (1. + run / self.ramp).clamp(0., 1.);
                let up = match self.lip {
                    Lip::Kicker | Lip::Hip => up * up,
                    Lip::Boot => up * up * up,
                    Lip::Drop => ease(0., 1., up),
                };
                let tail = landing * (1. - run / length).clamp(0., 1.);
                let down = lerp(tail, 1., ease(face, 0., run));
                let rise = self.height * up * down * ease(1.5, 1., side);
                if rise > 0. {
                    h[j * n + i] += rise as f32;
                }
                // Nothing to hit on the way in or where the skier comes down.
                if side < 1.6 && (-40. ..70.).contains(&raw_run) && i % 2 == 0 && j % 2 == 0 {
                    mask[j / 2 * m + i / 2] |= CLEAR;
                    if (-self.ramp..12.).contains(&raw_run) {
                        mask[j / 2 * m + i / 2] |= BUILT;
                    }
                }
            }
        }
    }
}

/// Gaussian mean of samples a metre apart. Past the ends the values carry on in
/// a straight line, so that the first and last stay where they are.
fn even_out(values: &[f64], spread: f64) -> Vec<f64> {
    let reach = (3. * spread).ceil() as isize;
    let weights: Vec<f64> = (-reach..=reach)
        .map(|k| exp(-0.5 * (k as f64 / spread).powi(2)))
        .collect();
    let total: f64 = weights.iter().sum();
    let last = values.len() as isize - 1;
    let at = |k: isize| {
        let end = k.clamp(0, last);
        let mirror = (2 * end - k).clamp(0, last);
        if end == k {
            values[k as usize]
        } else {
            2. * values[end as usize] - values[mirror as usize]
        }
    };
    (0..=last)
        .map(|i| {
            let sum: f64 = (-reach..=reach)
                .zip(&weights)
                .map(|(k, w)| w * at(i + k))
                .sum();
            sum / total
        })
        .collect()
}

/// Heights a metre apart, changed as little as possible so that they fall by an
/// angle between the two, degrees. The first and last stay where they are.
fn grade(heights: &[f64], (gentle, steep): (f64, f64)) -> Vec<f64> {
    let fall = |degrees: f64| tan(degrees.to_radians());
    let (low, high) = (fall(gentle), fall(steep));
    let last = heights.len() - 1;
    // Fill below the start, cut above the end and do half of each in between.
    let share = |k: usize| {
        let ends = (last as f64 * 0.5).min(200.);
        0.5 * (ease(0., ends, k as f64) + ease(last as f64 - ends, last as f64, k as f64))
    };
    let mix = |cut: Vec<f64>, fill: Vec<f64>| -> Vec<f64> {
        (0..=last)
            .map(|k| lerp(fill[k], cut[k], share(k)))
            .collect()
    };
    let mut y = heights.to_vec();
    // Going over from filling to cutting adds a little fall of its own, less each time.
    for _ in 0..6 {
        let (mut cut, mut fill) = (y.clone(), y);
        for k in 0..last {
            let (up, down) = (last - 1 - k, k + 1);
            cut[up] = cut[up].min(cut[up + 1] + high);
            fill[down] = fill[down].max(fill[down - 1] - high);
        }
        y = mix(cut, fill);
        let (mut cut, mut fill) = (y.clone(), y);
        for k in 0..last {
            let (up, down) = (last - 1 - k, k + 1);
            cut[down] = cut[down].min(cut[down - 1] - low);
            fill[up] = fill[up].max(fill[up + 1] + low);
        }
        // Here it is the cut that keeps the start, and the fill that keeps the end.
        y = mix(fill, cut);
    }
    y
}

impl Run {
    pub fn fits(&self) -> bool {
        self.width > 0.
            && self.even > 0.
            && self.bank.is_finite()
            && self.clear.is_none_or(|c| c >= 0.)
            && (self.pitch).is_none_or(|(low, high)| 0. <= low && low < high && high < 80.)
            && (self.mouth).is_none_or(|(w, bank, l)| w > 0. && bank.is_finite() && l > 0.)
    }
    /// How far the opening has narrowed `at` metres down the line, 0 to 1.
    fn narrowed(&self, at: f64) -> f64 {
        self.mouth.map_or(1., |(_, _, l)| ease(0.4 * l, l, at))
    }
    /// Half width and bank of the floor `at` metres down the line.
    pub fn floor(&self, at: f64) -> (f64, f64) {
        let (width, bank, _) = self.mouth.unwrap_or((self.width, self.bank, 0.));
        let t = self.narrowed(at);
        (lerp(width, self.width, t), lerp(bank, self.bank, t))
    }
    /// How far to each side nothing stands `at` metres down the line, over the half
    /// width of the floor there. More in the opening, where nobody has settled yet.
    fn clearing(&self, at: f64) -> f64 {
        let rest = self.clear.map_or(1.2, |c| c / self.width);
        lerp(rest.max(1.6), rest, self.narrowed(at))
    }
    /// The same in metres, if the run asks for a distance of its own.
    pub fn open(&self, at: f64) -> Option<f64> {
        self.clear.filter(|c| *c > 0.)?;
        Some(self.clearing(at) * self.floor(at).0)
    }
    /// Shapes the ground along `path`, in steps of about a metre, from `from`
    /// metres on. Keeps the height of the hill over long stretches.
    fn sculpt(&self, land: &mut Grid, path: &[(f64, f64)], from: f64) {
        let Grid { h, mask, n, m } = land;
        let (n, m) = (*n, *m);
        // Round the corners of the line.
        let (xs, zs): (Vec<_>, Vec<_>) = path.iter().copied().unzip();
        let (xs, zs) = (even_out(&xs, 20.), even_out(&zs, 20.));
        // The height of the hill, averaged over the floor.
        let along = |k: usize| {
            let (a, b) = (k.saturating_sub(1), (k + 1).min(xs.len() - 1));
            let (dx, dz) = (xs[b] - xs[a], zs[b] - zs[a]);
            let length = hypot(dx, dz).max(1e-9);
            (dx / length, dz / length)
        };
        let ground = |x: f64, z: f64| {
            crate::weights(x, z, 2., n)
                .iter()
                .map(|&(k, w)| h[k] as f64 * w)
                .sum::<f64>()
        };
        let heights: Vec<f64> = (0..xs.len())
            .map(|k| {
                let (dx, dz) = along(k);
                let sum: f64 = (-4..=4)
                    .map(|i| {
                        let side = i as f64 * 0.2 * self.floor(k as f64).0;
                        ground(xs[k] - dz * side, zs[k] + dx * side)
                    })
                    .sum();
                sum / 9.
            })
            .collect();
        let graded = match self.pitch {
            Some(pitch) => grade(&heights, pitch),
            None => heights.clone(),
        };
        let floor = even_out(&graded, self.even);
        // Next to a deep cut or fill the hill takes over again more slowly.
        let deep: Vec<f64> = heights
            .iter()
            .zip(&graded)
            .map(|(a, b)| 1.5 * (a - b).abs())
            .collect();
        let shoulder: Vec<f64> = if self.pitch.is_some() {
            even_out(&deep, 15.)
                .iter()
                .enumerate()
                .map(|(k, d)| d.max(self.floor(k as f64).0))
                .collect()
        } else {
            (0..deep.len()).map(|k| self.floor(k as f64).0).collect()
        };

        // The nearest point of the line to each post beside it.
        let posts = |c: f64, reach: f64| {
            ((c - reach).max(0.) * 0.5).ceil() as usize..=(((c + reach) * 0.5) as usize).min(n - 1)
        };
        let mut near = vec![(f64::INFINITY, 0); n * n];
        for k in 0..xs.len() {
            let width = self.floor(k as f64).0;
            let reach = (width * self.clearing(k as f64)).max(width + shoulder[k]);
            for j in posts(zs[k], reach) {
                for i in posts(xs[k], reach) {
                    let d = hypot(i as f64 * 2. - xs[k], j as f64 * 2. - zs[k]);
                    let best = &mut near[j * n + i];
                    if d < best.0 {
                        *best = (d, k);
                    }
                }
            }
        }
        let end = path.len() as f64;
        // A graded line has its own floor from the start.
        let lead = match (self.pitch, self.mouth) {
            (_, Some(_)) => 25.,
            (Some(_), _) => 40.,
            _ => 120.,
        };
        for (post, (d, k)) in near.into_iter().enumerate() {
            if d == f64::INFINITY {
                continue;
            }
            let run = k as f64;
            let (width, edge) = self.floor(run);
            let side = d / width;
            let ends = ease(from, from + lead, run) * ease(end, end - 120., run);
            let (i, j) = (post % n, post / n);
            if ends > 0. && i % 2 == 0 && j % 2 == 0 && side <= self.clearing(run) {
                let groomed = self.groomed && side <= 1.;
                mask[j / 2 * m + i / 2] |= CLEAR | if groomed { GROOM | TRAIL } else { 0 };
            }
            let weight = ends * ease(width + shoulder[k], width, d);
            if weight <= 0. {
                continue;
            }
            // Round off the bank beyond the edge of the floor.
            let over = side.min(2.);
            let bank = over * over - 2. * (over - 1.).max(0.).powi(2);
            // Between samples the floor falls away evenly.
            let (dx, dz) = along(k);
            let past = (i as f64 * 2. - xs[k]) * dx + (j as f64 * 2. - zs[k]) * dz;
            let (a, b) = (k.saturating_sub(1), (k + 1).min(floor.len() - 1));
            let grade = (floor[b] - floor[a]) / hypot(xs[b] - xs[a], zs[b] - zs[a]).max(1e-9);
            let bed = floor[k] + grade * past.clamp(-1., 1.) + edge * bank;
            h[post] = lerp(h[post] as f64, bed, weight) as f32;
        }
    }
}

// Break up the exposed crags after cutting the cirques. Measure the broad
// incline over eight metres so little ripples cannot nucleate new cliffs.
fn fracture_rock(h: &mut [f32], n: usize, seed: u64, r: Relief) {
    let bed = h.to_vec();
    for j in 2..n - 2 {
        for i in 2..n - 2 {
            let k = j * n + i;
            let dx = bed[k + 2] - bed[k - 2];
            let dz = bed[k + 2 * n] - bed[k - 2 * n];
            let amount = ease(0.84, 1.32, hypotf(dx, dz) as f64 / 8.);
            if amount == 0. {
                continue;
            }
            let (x, z, y) = ((2 * i) as f64, (2 * j) as f64, bed[k] as f64);
            let fault = noise(seed ^ 36, (x - 0.24 * z) / 30., (z + 0.37 * x) / 37.);
            let strata = (y - 0.22 * x + 7. * fault) / 8.;
            let block = noise(seed ^ 43, (0.74 * x + 0.68 * z) / 6., strata);
            let fluting = noise(seed ^ 145, (x + 9. * fault) / 10., z / 45.);
            h[k] += (amount
                * r.detail
                * (0.85 * block + 1.12 * fluting + 0.48 * noise(seed ^ 2, x / 3.6, z / 4.)))
                as f32;
        }
    }
}

// Each cluster descends in irregular steps. Rotate each cap locally.
fn pillows(h: &mut [f32], n: usize, seed: u64, cx: f64, cz: f64, w: f64, l: f64, a: f64) {
    let mut rng = firn_sim::math::Pcg32::new(seed, cx as u64);
    for _ in 0..16 {
        let mut x = cx + rng.range(-w, w);
        let mut z = cz + rng.range(-l, 0.68 * l);
        for _ in 0..5 {
            let angle = rng.range(-0.85, 0.85);
            let (c, s) = (cos(angle), sin(angle));
            let size = rng.range(4.6, 9.7);
            let amp = rng.range(1.5, a);
            for j in ((z - 11.) * 0.5) as usize..=(((z + 11.) * 0.5) as usize).min(n - 1) {
                for i in ((x - 11.) * 0.5) as usize..=(((x + 11.) * 0.5) as usize).min(n - 1) {
                    let (dx, dz) = (i as f64 * 2. - x, j as f64 * 2. - z);
                    let d = ((dx * c + dz * s) / size).powi(2)
                        + ((dz * c - dx * s) / (size * 0.72)).powi(2);
                    h[j * n + i] += (amp * ease(1., 0., d)) as f32;
                }
            }
            x += rng.range(-9., 9.);
            z += rng.range(12., 21.);
        }
    }
}

#[cfg(test)]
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
        if i < n || i >= n * (n - 1) || i.is_multiple_of(n) || i % n == n - 1 {
            continue;
        }
        let mut total = 0.;
        let parts = neighbors(i, n).map(|(j, d)| {
            let slope = ((h[i] - h[j]) * d).max(0.);
            let weight = slope * slope * slope * d;
            total += weight;
            (j, weight)
        });
        if total > 0. {
            for (j, p) in parts {
                water[j] += water[i] * (p / total)
            }
        }
    }
    water
}

fn neighbors(i: usize, n: usize) -> [(usize, f32); 8] {
    let d = std::f32::consts::FRAC_1_SQRT_2;
    [
        (i - 1, 1.),
        (i + 1, 1.),
        (i - n, 1.),
        (i + n, 1.),
        (i - n - 1, d),
        (i - n + 1, d),
        (i + n - 1, d),
        (i + n + 1, d),
    ]
}

fn erode(h: &mut [f32], n: usize, wear: Wear) {
    for _ in 0..wear.rain {
        drain(h, n);
        let area = flow(h, n);
        for i in n..h.len() - n {
            if i % n == 0 || i % n == n - 1 {
                continue;
            }
            let rise = hypotf(h[i + 1] - h[i - 1], h[i + n] - h[i - n]) * 0.5;
            h[i] -= (0.004 * area[i].sqrt()).min(0.082) * rise;
        }
    }
    for _ in 0..wear.slides {
        let mut next = h.to_vec();
        for i in n..h.len() - n {
            if i % n == 0 || i % n == n - 1 {
                continue;
            }
            for (j, d) in neighbors(i, n) {
                let slip = 0.105 * ((h[i] - h[j]) * d - 7.6).max(0.);
                next[i] -= slip;
                next[j] += slip;
            }
        }
        h.copy_from_slice(&next)
    }
    drain(h, n)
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
