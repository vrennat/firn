//! A place in small, so that the menus can show it before it is built or loaded.
//! `cargo xtask world ID` writes it to `data/mountains/ID.map`.
use crate::{Mountain, World, weights};

/// Posts along each side of the current v2 miniature file (~11 m spacing on 3.2 km).
const SIDE: usize = 289;
/// Legacy v1 miniature post count (161x161, 3 bytes/post).
const LEGACY_SIDE: usize = 161;
/// The file counts height from this far below the lowest ground.
const BELOW: f64 = 100.;
/// v2 height step in metres (0.05 m gives 3,276 m vertical range in u16).
const HEIGHT_STEP: f64 = 0.05;

static FILES: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/miniatures.rs"));

/// Ground in rows from west to east, the northernmost first.
#[derive(Clone, Debug)]
pub struct Miniature {
    /// Posts in a row.
    pub across: usize,
    /// Metres between posts.
    pub step: f64,
    pub heights: Vec<f32>,
    pub cover: Vec<Cover>,
}

/// What lies around a post, as shares of the ground.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cover {
    pub trees: f32,
    pub rock: f32,
    pub groomed: f32,
    pub piste: f32,
    pub cliff: f32,
}

impl Miniature {
    fn read(bytes: &[u8], size: f64, low: f64) -> Option<Self> {
        if bytes.len() == 4 * SIDE * SIDE {
            let (heights, cover) = bytes.split_at_checked(2 * SIDE * SIDE)?;
            let height = |b: &[u8; 2]| {
                (low - BELOW + f64::from(u16::from_le_bytes(*b)) * HEIGHT_STEP) as f32
            };
            let share =
                |word: u16, shift: u8, top: u16| f32::from(word >> shift & top) / top as f32;
            return Some(Self {
                across: SIDE,
                step: size / (SIDE - 1) as f64,
                heights: heights.as_chunks::<2>().0.iter().map(height).collect(),
                cover: cover
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|b| {
                        let w = u16::from_le_bytes(*b);
                        Cover {
                            trees: share(w, 12, 15),
                            rock: share(w, 8, 15),
                            groomed: share(w, 5, 7),
                            piste: share(w, 3, 3),
                            cliff: share(w, 0, 7),
                        }
                    })
                    .collect(),
            });
        }
        // Fallback reader for older 161x161 3-byte miniatures.
        let (heights, cover) = bytes.split_at_checked(2 * LEGACY_SIDE * LEGACY_SIDE)?;
        if cover.len() != LEGACY_SIDE * LEGACY_SIDE {
            return None;
        }
        let height = |b: &[u8; 2]| (low - BELOW + f64::from(u16::from_le_bytes(*b)) * 0.1) as f32;
        let share = |byte: u8, shift: u8, top: u8| f32::from(byte >> shift & top) / f32::from(top);
        Some(Self {
            across: LEGACY_SIDE,
            step: size / (LEGACY_SIDE - 1) as f64,
            heights: heights.as_chunks::<2>().0.iter().map(height).collect(),
            cover: (cover.iter())
                .map(|&b| Cover {
                    trees: share(b, 5, 7),
                    rock: share(b, 2, 7),
                    groomed: share(b, 0, 3),
                    piste: 0.0,
                    cliff: 0.0,
                })
                .collect(),
        })
    }
    pub fn rows(&self) -> usize {
        self.heights.len() / self.across
    }
    /// Height at `x`, `z` metres from the north-west corner.
    pub fn height(&self, x: f64, z: f64) -> f64 {
        let axis = |p: f64, n: usize| {
            let t = (p / self.step).clamp(0., (n - 1) as f64);
            let i = (t as usize).min(n - 2);
            (i, t - i as f64)
        };
        let ((i, u), (j, v)) = (axis(x, self.across), axis(z, self.rows()));
        let y = |i: usize, j: usize| f64::from(self.heights[j * self.across + i]);
        (1. - v) * ((1. - u) * y(i, j) + u * y(i + 1, j))
            + v * ((1. - u) * y(i, j + 1) + u * y(i + 1, j + 1))
    }
}

impl Mountain {
    /// None if it was never made, or by an older version.
    pub fn miniature(&self) -> Option<Miniature> {
        let (_, bytes) = FILES.iter().find(|(id, _)| *id == self.id)?;
        Miniature::read(bytes, self.size as f64, self.heights.0)
    }
}

impl World {
    /// The contents of `data/mountains/ID.map`.
    pub fn miniature_file(&self) -> Vec<u8> {
        use firn_sim::terrain::Terrain;
        let step = self.size() / (SIDE - 1) as f64;
        let low = self.mountain().heights.0 - BELOW;
        let at = |k: usize| ((k % SIDE) as f64 * step, (k / SIDE) as f64 * step);
        // Tight 3x3 anti-aliasing kernel preserves couloirs, cliff lips and pipes.
        let reach = 1_i32;
        let around = move |k: usize| {
            let (x, z) = at(k);
            (-reach..=reach).flat_map(move |j| {
                (-reach..=reach).map(move |i| {
                    (
                        (x + 2. * f64::from(i)).clamp(0., self.size()),
                        (z + 2. * f64::from(j)).clamp(0., self.size()),
                    )
                })
            })
        };
        let count = f64::from((2 * reach + 1).pow(2));
        let height = |(x, z)| -> f64 {
            // Include curved park/pipe walls so Halfmoon and Park show their walls!
            if self.park().is_some() || self.shapes().is_some() {
                return self.surface(x, z).height;
            }
            let posts = weights(x, z, 2., self.posts());
            posts
                .iter()
                .map(|&(k, w)| f64::from(self.ground()[k]) * w)
                .sum()
        };
        let heights = (0..SIDE * SIDE).flat_map(|k| {
            let y = around(k).map(height).sum::<f64>() / count;
            let code = ((y - low) / HEIGHT_STEP).round().clamp(0., 65535.) as u16;
            code.to_le_bytes()
        });
        let paint = self.paint();
        let cover = (0..SIDE * SIDE).flat_map(|k| {
            let mean = |f: &dyn Fn(f64, f64) -> f64, top: f64| {
                let sum: f64 = around(k).map(|(x, z)| f(x, z)).sum();
                (sum / count * top).round().clamp(0., top) as u16
            };
            let trees = |x, z| f64::from(self.land(x, z).tree_density).min(1.);
            let rock = |x, z| f64::from(self.land(x, z).rock).min(1.);
            let groomed = |x, z| f64::from(u8::from(self.groomed(x, z)));
            let piste = |x, z| {
                let dyed = paint.as_ref().is_some_and(|p| {
                    let s = p.side;
                    let i = ((x / self.size() * s as f64) as usize).min(s - 1);
                    let j = ((z / self.size() * s as f64) as usize).min(s - 1);
                    let c = p.cells[j * s + i];
                    c[0].max(c[1]) > 40
                });
                f64::from(u8::from(self.piste(x, z) || dyed))
            };
            let cliff = |x, z| {
                let ny = self.surface(x, z).normal().y;
                ((0.76 - ny) / 0.34).clamp(0., 1.)
            };
            let word = mean(&trees, 15.) << 12
                | mean(&rock, 15.) << 8
                | mean(&groomed, 7.) << 5
                | mean(&piste, 3.) << 3
                | mean(&cliff, 7.);
            word.to_le_bytes()
        });
        heights.chain(cover).collect()
    }
}
