//! Draws the stored ground of the places that do not come from ridge lines:
//!
//! `cargo run --release --features fit --example heights -- kiln DEM.tif`
//! `cargo run --release --features fit --example heights -- stormglass DEM.tif`
//! `cargo run --release --features fit --example heights -- paperwood`
//! `cargo run --release --features fit --example heights -- nightjar`
//! `cargo run --release --features fit --example heights -- alderhorn`
//!
//! It writes `data/mountains/<id>.heights`, a height every 8 m in rows from north
//! to south as little-endian `u16`. The two heights it tells belong to 0 and 65535
//! and go into `heights` in `<id>.ron`.
//! `docs/places.md` says where to get the elevation data and how to credit it.

use std::{fs::File, io::BufReader, path::Path};

use firn_sim::math::{lerp, smoothstep as ease};
use tiff::decoder::{Decoder, DecodingResult};

#[path = "heights/alderhorn.rs"]
mod alderhorn;

/// Metres between the posts of a stored ground.
const STEP: f64 = 8.;

type Failure = Box<dyn std::error::Error>;

fn main() -> Result<(), Failure> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let tile = |step| Grid::read(args.get(1).ok_or("which elevation file?")?, step);
    let name = args.first().ok_or("which place?")?;
    let ground = match name.as_str() {
        "kiln" => kiln(tile(4.)?),
        "stormglass" => stormglass(tile(4.)?),
        "paperwood" => paperwood(),
        "nightjar" => nightjar(),
        "alderhorn" => alderhorn::draw(),
        _ => return Err("kiln, stormglass, paperwood, nightjar or alderhorn".into()),
    };
    let path = format!("data/mountains/{name}.heights");
    let (low, high) = ground.write(&path)?;
    println!("{path}: {low:.1} to {high:.1} m");
    Ok(())
}

/// Square heights, rows from north to south.
struct Grid {
    posts: usize,
    step: f64,
    y: Vec<f64>,
}

impl Grid {
    fn new(size: f64, height: impl Fn(f64, f64) -> f64) -> Self {
        let posts = (size / STEP) as usize + 1;
        let y = (0..posts * posts)
            .map(|k| height((k % posts) as f64 * STEP, (k / posts) as f64 * STEP))
            .collect();
        Self {
            posts,
            step: STEP,
            y,
        }
    }

    fn read(path: impl AsRef<Path>, step: f64) -> Result<Self, Failure> {
        let mut file = Decoder::new(BufReader::new(File::open(path)?))?;
        let (width, height) = file.dimensions()?;
        let DecodingResult::F32(y) = file.read_image()? else {
            return Err("expected 32-bit float heights".into());
        };
        if width != height || y.iter().any(|y| !(0.0..9000.).contains(y)) {
            return Err("expected a square without holes".into());
        }
        Ok(Self {
            posts: width as usize,
            step,
            y: y.into_iter().map(f64::from).collect(),
        })
    }

    fn write(&self, path: &str) -> Result<(f64, f64), Failure> {
        let low = self.y.iter().copied().fold(f64::MAX, f64::min).floor();
        let high = self.y.iter().copied().fold(f64::MIN, f64::max).ceil();
        let bytes: Vec<u8> = self
            .y
            .iter()
            .flat_map(|y| (((y - low) / (high - low) * 65535.).round() as u16).to_le_bytes())
            .collect();
        std::fs::write(path, bytes)?;
        Ok((low, high))
    }

    /// Height at a place in metres from the north-west corner.
    fn at(&self, x: f64, z: f64) -> f64 {
        let axis = |v: f64| {
            let t = (v / self.step).clamp(0., (self.posts - 1) as f64);
            let i = (t as usize).min(self.posts - 2);
            (i, t - i as f64)
        };
        let ((i, u), (j, v)) = (axis(x), axis(z));
        let k = j * self.posts + i;
        lerp(
            lerp(self.y[k], self.y[k + 1], u),
            lerp(self.y[k + self.posts], self.y[k + self.posts + 1], u),
            v,
        )
    }

    /// Gaussian blur, `spread` in metres.
    fn blur(mut self, spread: f64) -> Self {
        let s = spread / self.step;
        let reach = (3. * s).ceil() as isize;
        let weights: Vec<f64> = (-reach..=reach)
            .map(|k| (-0.5 * (k as f64 / s).powi(2)).exp())
            .collect();
        let total: f64 = weights.iter().sum();
        let n = self.posts;
        for along in [1, n] {
            let old = self.y.clone();
            for (k, y) in self.y.iter_mut().enumerate() {
                let (from, i) = if along == 1 {
                    (k - k % n, k % n)
                } else {
                    (k % n, k / n)
                };
                *y = (-reach..=reach)
                    .zip(&weights)
                    .map(|(d, w)| {
                        w * old[from + along * i.saturating_add_signed(d).min(n - 1)] / total
                    })
                    .sum();
            }
        }
        self
    }

    fn change(&mut self, height: impl Fn(f64, f64, f64) -> f64) {
        for (k, y) in self.y.iter_mut().enumerate() {
            let (x, z) = ((k % self.posts) as f64, (k / self.posts) as f64);
            *y = height(x * self.step, z * self.step, *y);
        }
    }

    /// Cuts or fills a way with an even fall. Its middle runs through `path`,
    /// (x, z, height), `half` metres to either side are nearly level across, and
    /// the hill takes over again within another `blend` metres.
    fn grade(&mut self, path: &[(f64, f64, f64)], half: f64, blend: f64, dish: f64) {
        let heights: Vec<f64> = path.iter().map(|p| p.2).collect();
        let mut along = vec![0.];
        for w in path.windows(2) {
            along.push(along[along.len() - 1] + (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1));
        }
        let knots: Vec<_> = along.iter().copied().zip(heights).collect();
        let last = along[along.len() - 1];
        self.change(|x, z, y| {
            let (mut near, mut run) = (f64::MAX, 0.);
            for (k, w) in path.windows(2).enumerate() {
                let (dx, dz) = (w[1].0 - w[0].0, w[1].1 - w[0].1);
                let length = dx.hypot(dz);
                let t = (((x - w[0].0) * dx + (z - w[0].1) * dz) / length.powi(2)).clamp(0., 1.);
                let d = (x - w[0].0 - t * dx).hypot(z - w[0].1 - t * dz);
                if d < near {
                    (near, run) = (d, along[k] + t * length);
                }
            }
            let ends = ease(0., 40., run) * ease(last, last - 60., run);
            let weight = ends * ease(half + blend, half, near);
            let side = (near / half).min(1.5);
            lerp(y, curve(&knots, run) + dish * side * side, weight)
        });
    }
}

/// Lets water cut valleys. Each step follows the steepest way down from every
/// post, gathers the area above it, and lowers the post toward the next one by
/// `cut` for the water it carries, while `creep` rounds the slopes between.
fn erode(ground: &mut Grid, steps: usize, cut: f64, creep: f64) {
    let n = ground.posts;
    let inner = |k: usize| k >= n && k < n * (n - 1) && !k.is_multiple_of(n) && k % n != n - 1;
    for step in 0..steps {
        let y = &mut ground.y;
        let mut order: Vec<usize> = (0..n * n).collect();
        order.sort_unstable_by(|&a, &b| y[a].total_cmp(&y[b]));
        let mut next = vec![None; n * n];
        for k in (0..n * n).filter(|&k| inner(k)) {
            let mut steepest = 0.;
            for (j, far) in [
                (k - 1, 1.),
                (k + 1, 1.),
                (k - n, 1.),
                (k + n, 1.),
                (k - n - 1, 1.414),
                (k - n + 1, 1.414),
                (k + n - 1, 1.414),
                (k + n + 1, 1.414),
            ] {
                // A little chance, so that streams do not run along the grid.
                let chance = noise(step as u64, j as f64 + 0.5, k as f64 * 0.37);
                let fall = (y[k] - y[j]) / far * (1. + 0.5 * chance);
                if fall > steepest {
                    (steepest, next[k]) = (fall, Some((j, far)));
                }
            }
        }
        let mut water = vec![1.; n * n];
        for &k in order.iter().rev() {
            if let Some((j, _)) = next[k] {
                water[j] += water[k];
            }
        }
        for &k in &order {
            if let Some((j, far)) = next[k] {
                let pull = cut * f64::sqrt(water[k]) / far;
                y[k] = (y[k] + pull * y[j]) / (1. + pull);
            }
        }
        let old = y.clone();
        for k in (0..n * n).filter(|&k| inner(k)) {
            y[k] += creep * (old[k - 1] + old[k + 1] + old[k - n] + old[k + n] - 4. * old[k]);
        }
    }
}

/// Smooth curve through rising knots, without overshoot.
fn curve(knots: &[(f64, f64)], at: f64) -> f64 {
    let end = knots.len() - 1;
    let i = (1..end).find(|&k| knots[k].0 >= at).unwrap_or(end);
    let slope = |k: usize| {
        let (a, b) = (knots[k.max(1) - 1], knots[k.max(1)]);
        (b.1 - a.1) / (b.0 - a.0)
    };
    let tangent = |k: usize| {
        if k == 0 || k == end {
            return slope(k.max(1));
        }
        let (a, b) = (slope(k), slope(k + 1));
        if a * b <= 0. {
            0.
        } else {
            2. * a * b / (a + b)
        }
    };
    let ((a, h), (b, k)) = (knots[i - 1], knots[i]);
    let w = b - a;
    let t = ((at - a) / w).clamp(0., 1.);
    let (p, q) = (tangent(i - 1) * w, tangent(i) * w);
    let (s, r) = (t * t, t * t * t);
    h * (2. * r - 3. * s + 1.) + p * (r - 2. * s + t) + k * (3. * s - 2. * r) + q * (r - s)
}

/// Smooth random values, one unit apart, about -1 to 1.
fn noise(seed: u64, x: f64, z: f64) -> f64 {
    let (a, b) = (x.floor(), z.floor());
    let at = |i: f64, j: f64| {
        let mut h = seed.wrapping_mul(0x9e6c_63d0_876a_68de)
            ^ ((a + i) as i64 as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
            ^ ((b + j) as i64 as u64).wrapping_mul(0xd1b5_4a32_d192_ed03);
        h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (h >> 32) as f64 / 2_147_483_648. - 1.
    };
    let (u, v) = (ease(0., 1., x - a), ease(0., 1., z - b));
    lerp(
        lerp(at(0., 0.), at(1., 0.), u),
        lerp(at(0., 1.), at(1., 1.), u),
        v,
    )
}

/// A lone volcano, 4 km across, skied on every side. The cone with its crater and
/// gullies is real. The lower flanks are steepened, so that they carry a skier to
/// the frozen flats around it, and the crater has a gate on its low side.
fn kiln(real: Grid) -> Grid {
    const SIZE: f64 = 4000.;
    const SCALE: f64 = 1.1;
    // Distance from the middle at which the cone meets the flats.
    const FOOT: f64 = 1620.;
    // Real height above the sea to height in the game.
    const HEIGHTS: [(f64, f64); 7] = [
        (250., 1420.),
        (400., 1620.),
        (480., 1752.),
        (600., 1932.),
        (720., 2100.),
        (840., 2250.),
        (1010., 2446.),
    ];
    let middle = real.step * (real.posts as f64) * 0.5;
    let real = real.blur(9.);
    let mut out = Grid::new(SIZE, |x, z| {
        let (x, z) = ((x - 0.5 * SIZE) / SCALE, (z - 0.5 * SIZE) / SCALE);
        curve(&HEIGHTS, real.at(middle + x, middle + z))
    });
    // Let the foot of the cone down to one level on every side.
    let bearing = |x: f64, z: f64| (z - 0.5 * SIZE).atan2(x - 0.5 * SIZE).to_degrees();
    let foot: Vec<(f64, f64)> = (-13..=13)
        .map(|k| {
            let b = f64::from(k) * 15.;
            let ring = (-3..=3).map(|i| {
                let (s, c) = (b + 5. * f64::from(i)).to_radians().sin_cos();
                out.at(0.5 * SIZE + FOOT * c, 0.5 * SIZE + FOOT * s)
            });
            (b, ring.sum::<f64>() / 7.)
        })
        .collect();
    let flat = |x: f64, z: f64| 1618. + 0.0022 * (x - z + SIZE);
    out.change(|x, z, y| {
        let r = (x - 0.5 * SIZE).hypot(z - 0.5 * SIZE);
        let y = y - ease(380., 1.1 * FOOT, r) * (curve(&foot, bearing(x, z)) - flat(x, z) - 12.);
        // Keep the lowest gullies above the flats, which are frozen water.
        let shore = FOOT + 90. + 70. * noise(3, x / 420., z / 420.);
        let ice = flat(x, z) + 1.2 * noise(5, x / 160., z / 160.);
        let y = ice + 0.5 * ((y - ice) + ((y - ice).powi(2) + 90.).sqrt());
        // Low islands and swells toward the edge, where the land around begins.
        let edge = 0.5 * SIZE - (x - 0.5 * SIZE).abs().max((z - 0.5 * SIZE).abs());
        let hills = 0.5 + 0.5 * noise(7, x / 170., z / 170.);
        let islands = (noise(11, x / 260., z / 260.) + 0.15).max(0.) * ease(1950., 2350., r);
        let rise = 26. * hills * ease(330., 0., edge) + 75. * islands;
        lerp(y, ice, ease(shore - 260., shore + 60., r)) + rise * ease(shore - 60., shore + 160., r)
    });
    // The gate: a way out of the crater, level across and falling to the east.
    let floor = out.at(2170., 2010.);
    let gate = [
        (1740., 2085., floor + 90.),
        (1880., 2040., floor + 58.),
        (2040., 2000., floor + 29.),
        (2200., 2010., floor),
        (2420., 2060., floor - 47.),
        (2620., 2105., floor - 92.),
        (2800., 2150., floor - 135.),
        (2960., 2190., floor - 175.),
        (3060., 2215., floor - 204.),
        (3160., 2280., floor - 240.),
    ];
    out.grade(&gate, 40., 78., 5.);
    out
}

/// Two deep, ice-cut bowls below a broad summit, 3.2 km across. Real ground with
/// east turned to the south. The far lower corner is let down, so that all of it
/// runs out into one valley.
fn stormglass(real: Grid) -> Grid {
    const SIZE: f64 = 3200.;
    let real = real.blur(5.);
    let at = |x: f64, z: f64| real.at(z, SIZE - x - real.step) + 850.;
    let low: Vec<(f64, f64)> = (0..=16)
        .map(|k| {
            let x = f64::from(k) * 200.;
            let row: Vec<f64> = (-4..=4)
                .map(|i| at((x + 40. * f64::from(i)).clamp(0., SIZE), 2850.))
                .collect();
            (x, row.iter().sum::<f64>() / 9.)
        })
        .collect();
    let mut out = Grid::new(SIZE, |x, z| {
        let down = ease(1000., 3000., z) * (curve(&low, x) - 1660.);
        at(x, z) - down
    });
    // The valley floor, with a low far bank.
    out.change(|x, z, y| {
        let river = 3040. + 30. * (x / 330.).sin();
        let floor = 1628. + 0.004 * x + 0.10 * (z - river).max(0.) + 0.07 * (river - z).max(0.);
        lerp(y, floor, ease(2760., river, z))
    });
    out
}

/// A forest hill under deep snow, 2.56 km across, cut by streams that wind down
/// to one valley. All of it is made up.
fn paperwood() -> Grid {
    const SIZE: f64 = 2560.;
    // Distance south and east of the middle of each stream.
    let streams: [&[(f64, f64)]; 4] = [
        &[
            (0., 760.),
            (400., 740.),
            (800., 830.),
            (1300., 740.),
            (1800., 960.),
            (2560., 1240.),
        ],
        &[
            (0., 1130.),
            (350., 1130.),
            (900., 1230.),
            (1500., 1150.),
            (2560., 1290.),
        ],
        &[
            (0., 1690.),
            (400., 1700.),
            (900., 1610.),
            (1400., 1670.),
            (1900., 1480.),
            (2560., 1330.),
        ],
        &[
            (0., 2180.),
            (500., 2160.),
            (1000., 2050.),
            (1500., 2100.),
            (2000., 1800.),
            (2560., 1380.),
        ],
    ];
    let fall = [
        (0., 2410.),
        (90., 2404.),
        (220., 2358.),
        (430., 2262.),
        (640., 2166.),
        (740., 2138.),
        (960., 2036.),
        (1160., 1948.),
        (1270., 1920.),
        (1500., 1822.),
        (1740., 1740.),
        (1960., 1682.),
        (2160., 1646.),
        (2340., 1628.),
        (2560., 1622.),
    ];
    let mut out = Grid::new(SIZE, |x, z| {
        // Benches and steeps do not lie level across the hill.
        let shift = 90. * noise(11, x / 520., z / 700.) + 30. * noise(12, x / 190., z / 240.);
        let mut y = curve(
            &fall,
            (z + shift * ease(60., 400., z) * ease(2300., 1700., z)).max(0.),
        );
        let deep = ease(130., 620., z) * ease(2500., 2050., z);
        for path in &streams {
            let d = (x - curve(path, z)) / 120.;
            y -= 14. * deep * (-d * d).exp();
        }
        // The hill falls away at both sides and the valley has a far bank.
        let side = (x - 260.).min(0.).powi(2) + (x - SIZE + 200.).max(0.).powi(2);
        y -= 0.0006 * side * ease(200., 700., z) * ease(2200., 1700., z);
        y + deep * (16. * noise(13, x / 150., z / 190.) + 5. * noise(14, x / 61., z / 67.))
    });
    erode(&mut out, 60, 0.007, 0.2);
    out = out.blur(6.);
    out.change(|_, z, y| y + 0.10 * (z - 2430.).max(0.));
    out
}

/// The village sits in the lee of a long tooth of rock. A single saddle
/// feeds both sides, then the bowls open into one meadow above the roofs.
/// Leave the flanks higher so the two outer lifts also get a full descent.
fn nightjar() -> Grid {
    let valley = [
        (0., 2280.),
        (135., 2218.),
        (300., 2162.),
        (444., 2110.),
        (590., 2050.),
        (766., 1964.),
        (902., 1918.),
        (1070., 1840.),
        (1200., 1808.),
        (1330., 1768.),
        (1410., 1750.),
        (1550., 1715.),
        (1640., 1709.),
        (1718., 1708.),
        (1792., 1720.),
    ];
    let mut hill = Grid::new(1792., |x, z| {
        let hump = |x0: f64, z0: f64, w: f64, l: f64| {
            let u = (x - x0) / w;
            let v = (z - z0) / l;
            (-u * u - v * v).exp()
        };
        let a = x - 896.;
        let side = ease(290., 845., a.abs());
        let open = ease(150., 460., z) * ease(1460., 1000., z);
        let walls = ease(480., 850., a.abs()) * ease(1650., 950., z);
        let gully = open * (16. * noise(8, x / 174., z / 236.) + 4. * noise(9, x / 77., z / 80.));
        let spur = hump(891. + 23. * (z / 68.).sin(), 668., 91., 242.)
            * ease(348., 506., z)
            * ease(959., 803., z);
        let rock = 114. + 21. * noise(10, x / 50., z / 66.) + 8. * noise(11, x / 19., z / 29.);
        let shoulders = 75. * hump(426., 517., 151., 198.)
            + 81. * hump(1354., 412., 124., 216.)
            + 43. * hump(1277., 1046., 85., 182.)
            + 44. * hump(540., 946., 99., 197.);
        let outskirts =
            walls * (89. * noise(12, x / 190., z / 270.) + 24. * noise(13, x / 66., z / 122.));
        curve(&valley, z)
            + 0.00025 * a * a * ease(1720., 1200., z)
            + 65. * side
            + 26. * hump(905., 1277., 50., 82.)
            + spur * rock
            + shoulders
            + gully
            + outskirts
            + 125. * (hump(391., 46., 230., 152.) + hump(1550., 75., 270., 220.))
    });
    erode(&mut hill, 36, 0.005, 0.14);
    // The traverse would otherwise run straight into the west buttress.
    // Shape the shelves at the scale of the mountain before the narrower
    // run floors and side hits are cut at two-metre resolution.
    hill.grade(
        &[
            (824., 363., 2139.),
            (767., 432., 2115.),
            (678., 502., 2087.),
            (587., 641., 2047.),
            (541., 753., 2019.),
            (494., 888., 1985.),
            (391., 1031., 1942.),
            (366., 1096., 1920.),
        ],
        23.,
        58.,
        0.75,
    );
    hill.grade(
        &[
            (280., 888., 2065.),
            (326., 933., 2015.),
            (391., 1031., 1942.),
            (441., 1113., 1898.),
            (518., 1262., 1833.),
            (650., 1366., 1783.),
            (719., 1455., 1744.),
        ],
        28.,
        49.,
        1.2,
    );
    hill.grade(
        &[
            (1438., 146., 2417.),
            (1461., 218., 2389.),
            (1483., 314., 2349.),
            (1539., 447., 2296.),
            (1593., 562., 2240.),
            (1559., 627., 2187.),
            (1490., 727., 2111.),
        ],
        28.,
        62.,
        0.9,
    );
    hill.blur(4.)
}
