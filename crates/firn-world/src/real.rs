//! A 998 m test hill from a kilometre-square GeoTIFF window (© swisstopo
//! for the Swiss examples). Read intersecting chunks only, including on 10 km DEMs.
use crate::{
    sample::{Sample, sample},
    stats::{Stats, measure},
};
use firn_sim::{
    snow::{ContactProfile, SurfaceDesc},
    terrain::{Bounds, Obstacle, SurfacePoint, Terrain},
};
use std::{fs::File, io::BufReader, path::Path};
use tiff::{
    decoder::{Decoder, DecodingResult},
    tags::Tag,
};

const SIDE: usize = 500;
pub struct RealTile {
    grid: Vec<Sample>,
    profile: ContactProfile,
    pub input_spacing: f64,
    pub stats: Stats,
}
impl RealTile {
    /// Top-left pixel in source coordinates. Box filter to 1 m, then to
    /// the game's 2 m grid before measuring statistics.
    pub fn load(
        path: impl AsRef<Path>,
        [left, top]: [usize; 2],
        profile: ContactProfile,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let mut dec = Decoder::new(BufReader::new(File::open(path)?))?;
        let (width, height) = dec.dimensions()?;
        let scale = dec.get_tag_f64_vec(Tag::ModelPixelScaleTag)?;
        if scale.len() < 2 || scale[0] != scale[1] || !matches!(scale[0], 0.5 | 1.) {
            return Err("expected square 0.5 or 1 metre pixels".into());
        }
        let ratio = (1. / scale[0]) as usize;
        let span = 1000 * ratio;
        if left.saturating_add(span) > width as usize || top.saturating_add(span) > height as usize
        {
            return Err("crop outside coverage".into());
        }
        let (cw, ch) = dec.chunk_dimensions();
        let mut metres = vec![0.; 1000 * 1000];
        for y in top / ch as usize..=(top + span - 1) / ch as usize {
            for x in left / cw as usize..=(left + span - 1) / cw as usize {
                let id = y as u32 * width.div_ceil(cw) + x as u32;
                let (w, h) = dec.chunk_data_dimensions(id);
                let DecodingResult::F32(data) = dec.read_chunk(id)? else {
                    return Err("expected floating point DEM".into());
                };
                let (x0, y0) = (x * cw as usize, y * ch as usize);
                for j in top.max(y0)..(top + span).min(y0 + h as usize) {
                    for i in left.max(x0)..(left + span).min(x0 + w as usize) {
                        let z = data[(j - y0) * w as usize + i - x0];
                        if !(500.0..=4900.).contains(&z) {
                            return Err(
                                format!("missing or non-alpine elevation {z} at {i},{j}").into()
                            );
                        }
                        metres[(j - top) / ratio * 1000 + (i - left) / ratio] +=
                            z / (ratio * ratio) as f32;
                    }
                }
            }
        }
        let mut ground = Vec::with_capacity(SIDE * SIDE);
        for j in 0..SIDE {
            for i in 0..SIDE {
                let p = 2 * j * 1000 + 2 * i;
                ground
                    .push((metres[p] + metres[p + 1] + metres[p + 1000] + metres[p + 1001]) * 0.25);
            }
        }
        let stats = measure(&ground, SIDE);
        Ok(Self {
            grid: ground
                .into_iter()
                .map(|y| Sample {
                    y: y + profile.depth as f32,
                    amplitude: 0.,
                })
                .collect(),
            profile,
            stats,
            input_spacing: scale[0],
        })
    }
}
impl Terrain for RealTile {
    fn surface(&self, x: f64, z: f64) -> SurfacePoint {
        sample(&self.grid, SIDE, x, z)
    }
    fn profile(&self, _: f64, _: f64, out: &mut ContactProfile) {
        out.clone_from(&self.profile)
    }
    fn appearance(&self, _: f64, _: f64) -> SurfaceDesc {
        self.profile.surface
    }
    fn bounds(&self) -> Bounds {
        Bounds {
            min_x: 0.,
            min_z: 0.,
            max_x: 998.,
            max_z: 998.,
        }
    }
    fn obstacles(&self, _: f64, _: f64, _: f64, _: &mut dyn FnMut(&Obstacle)) {}
}
