//! A place in small, so that the menus can show it before it is built or loaded.
//! `cargo xtask world ID` writes it to `data/mountains/ID.map`.
use crate::{Mountain, World, weights};

/// Posts along each side of the file.
const SIDE: usize = 161;
/// The file counts height in steps of 0.1 m from this far below the lowest ground.
const BELOW: f64 = 100.;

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
}

impl Miniature {
    fn read(bytes: &[u8], size: f64, low: f64) -> Option<Self> {
        let (heights, cover) = bytes.split_at_checked(2 * SIDE * SIDE)?;
        if cover.len() != SIDE * SIDE {
            return None;
        }
        let height = |b: &[u8; 2]| (low - BELOW + f64::from(u16::from_le_bytes(*b)) * 0.1) as f32;
        let share = |byte: u8, shift: u8, top: u8| f32::from(byte >> shift & top) / f32::from(top);
        Some(Self {
            across: SIDE,
            step: size / (SIDE - 1) as f64,
            heights: heights.as_chunks::<2>().0.iter().map(height).collect(),
            cover: (cover.iter())
                .map(|&b| Cover {
                    trees: share(b, 5, 7),
                    rock: share(b, 2, 7),
                    groomed: share(b, 0, 3),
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
        let step = self.size() / (SIDE - 1) as f64;
        let low = self.mountain().heights.0 - BELOW;
        let at = |k: usize| ((k % SIDE) as f64 * step, (k / SIDE) as f64 * step);
        // The mean over a square of posts 2 m apart, half as wide as the step.
        let reach = (step / 8.).round() as i32;
        let around = move |k: usize| {
            let (x, z) = at(k);
            (-reach..=reach).flat_map(move |j| {
                (-reach..=reach).map(move |i| (x + 2. * f64::from(i), z + 2. * f64::from(j)))
            })
        };
        let count = f64::from((2 * reach + 1).pow(2));
        let height = |(x, z)| -> f64 {
            let posts = weights(x, z, 2., self.posts());
            posts
                .iter()
                .map(|&(k, w)| f64::from(self.ground()[k]) * w)
                .sum()
        };
        let heights = (0..SIDE * SIDE).flat_map(|k| {
            let y = around(k).map(height).sum::<f64>() / count;
            (((y - low) * 10.).round() as u16).to_le_bytes()
        });
        let cover = (0..SIDE * SIDE).map(|k| {
            let mean = |f: &dyn Fn(f64, f64) -> f64, top: f64| {
                let sum: f64 = around(k).map(|(x, z)| f(x, z)).sum();
                (sum / count * top).round() as u8
            };
            let trees = |x, z| f64::from(self.land(x, z).tree_density).min(1.);
            let rock = |x, z| f64::from(self.land(x, z).rock).min(1.);
            let groomed = |x, z| f64::from(u8::from(self.groomed(x, z)));
            mean(&trees, 7.) << 5 | mean(&rock, 7.) << 2 | mean(&groomed, 3.)
        });
        heights.chain(cover).collect()
    }
}
