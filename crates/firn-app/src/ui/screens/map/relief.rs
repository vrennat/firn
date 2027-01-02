//! Drape detailed hill shading and contours over the place chooser's relief.
//! Keep the texture on the GPU between turns of the map.
use super::*;
use crate::ui::relief::Relief;
use crate::{game::places::Place, ride::Hill};
use egui::{ColorImage, TextureHandle, TextureOptions};
use glam::Vec3;
use std::sync::Arc;

#[derive(Clone)]
pub(super) struct Sheet {
    id: &'static str,
    pub model: Arc<Relief>,
    pub texture: TextureHandle,
}

pub(super) fn sheet(ctx: &egui::Context, game: &GameSession) -> Sheet {
    let key = egui::Id::unique("mountain_sheet");
    let id = game.ride.place();
    if let Some(sheet) = ctx.data(|data| data.get_temp::<Sheet>(key))
        && sheet.id == id
    {
        return sheet;
    }
    let place = game.mapped_place();
    let image = chart(place, &game.ride.hill);
    let texture = ctx.load_texture(
        "mountain relief",
        egui::ImageData::Color(image),
        TextureOptions::LINEAR,
    );
    // Retain just the last sheet, even after touring every resort.
    let sheet = Sheet {
        id: &place.id,
        texture,
        model: game
            .mapped_place()
            .relief
            .clone()
            .unwrap_or_else(|| unbaked(game)),
    };
    ctx.data_mut(|data| data.insert_temp(key, sheet.clone()));
    sheet
}

// A new mountain can be skied before xtask has made its .map file.
fn unbaked(game: &GameSession) -> Arc<Relief> {
    let width = 129;
    let step = game.mapped_place().size.x / (width - 1) as f64;
    let rows = (game.mapped_place().size.y / step).round() as usize + 1;
    let bounds = game.ride.hill.bounds();
    let heights = (0..rows * width)
        .map(|i| {
            let x = bounds.min_x + (i % width) as f64 * step;
            let z = bounds.min_z + (i / width) as f64 * step;
            game.ride.hill.height(x, z) as f32
        })
        .collect();
    let ground = firn_world::Miniature {
        across: width,
        step,
        heights,
        cover: vec![Default::default(); rows * width],
    };
    Arc::new(Relief::new(ground, DVec2::Y))
}

/// Bilinear interpolation of the actual 2 m posts. A full physics query for
/// every texel would also look up surface types, contacts and slope.
fn sample(world: &firn_world::World, x: f32, z: f32) -> f32 {
    let n = world.posts();
    let (u, v) = (x * 0.5, z * 0.5);
    let (i, j) = ((u as usize).min(n - 2), (v as usize).min(n - 2));
    let (a, b) = (u - i as f32, v - j as f32);
    let grid = world.ground();
    let row = |k| grid[k] * (1. - a) + grid[k + 1] * a;
    row(j * n + i) * (1. - b) + row((j + 1) * n + i) * b
}

pub(super) fn interval(game: &GameSession) -> f32 {
    spacing(game.mapped_place())
}

fn spacing(place: &Place) -> f32 {
    let (low, high) = place.heights;
    if high - low > 800. {
        25.
    } else if high - low > 300. {
        10.
    } else {
        5.
    }
}

pub(super) const LAKE: DVec2 = DVec2::new(2500., 2800.);

// Depth is measured in the connected basin. Low ground at Icehouse
// and dry islands retain their ordinary shading and contours.
fn lake(depth: f32) -> Vec3 {
    let shallows = Vec3::new(93., 184., 190.);
    let deep = Vec3::new(35., 97., 147.);
    shallows.lerp(deep, (depth / 24.).clamp(0., 1.).sqrt())
}

// Both maps use the same contour texture. Bake it once on the loading
// thread so dropping in does not start a million terrain samples.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn prepare_chart(hill: &Hill) {
    if let Some(world) = hill.world()
        && let Some(place) = crate::game::places::places()
            .iter()
            .find(|p| p.id == world.mountain().id)
    {
        chart(place, hill);
    }
}

fn chart(place: &Place, hill: &Hill) -> Arc<ColorImage> {
    place
        .chart
        .get_or_init(|| Arc::new(raster(place, hill)))
        .clone()
}

fn raster(place: &Place, hill: &Hill) -> ColorImage {
    let size = place.size.as_vec2();
    let world = hill.world();
    let shapes = hill.shapes();
    let origin = hill.bounds();
    // Resolve the terrain grid even on a zoomed-in high DPI disc.
    let width = if world.is_some() { 2048. } else { 384. };
    let dims = (size * (width / size.max_element())).round();
    let [w, h] = [dims.x as usize, dims.y as usize];
    let step = size.x / dims.x;
    let mut heights = Vec::with_capacity(w * h);
    for j in 0..h {
        for i in 0..w {
            let (x, z) = ((i as f32 + 0.5) * step, (j as f32 + 0.5) * step);
            let y = match world {
                Some(m) => {
                    let height = sample(m, x, z);
                    // A curved pipe or bowl lies above the regular elevation grid.
                    if let Some(shapes) = shapes {
                        let base = firn_sim::terrain::SurfacePoint {
                            height: height.into(),
                            dhdx: 0.,
                            dhdz: 0.,
                        };
                        shapes.over(base, x.into(), z.into()).height as f32
                    } else {
                        height
                    }
                }
                None => {
                    hill.height(origin.min_x + f64::from(x), origin.min_z + f64::from(z)) as f32
                }
            };
            heights.push(y);
        }
    }
    let spacing = spacing(place);
    let horseshoe = place.id == "horseshoe";
    let mut pixels = Vec::with_capacity(w * h);
    // Low northwesterly light. A second, coarser normal makes the large
    // folds readable even when individual rolls are smaller than a pixel.
    let mut horizon = vec![f32::NEG_INFINITY; w];
    for j in 0..h {
        let mut upwind = f32::NEG_INFINITY;
        for (i, previous) in horizon.iter_mut().enumerate() {
            let y = heights[j * w + i];
            let slope = |radius: usize| {
                let l = i.saturating_sub(radius);
                let r = (i + radius).min(w - 1);
                let t = j.saturating_sub(radius);
                let b = (j + radius).min(h - 1);
                let dx = (heights[j * w + r] - heights[j * w + l]) / ((r - l) as f32 * step);
                let dz = (heights[b * w + i] - heights[t * w + i]) / ((b - t) as f32 * step);
                Vec3::new(dx, 1., dz)
            };
            let fine = slope(1);
            let n = fine
                .lerp(slope(if world.is_some() { 16 } else { 8 }), 0.42)
                .normalize();
            let light = n.dot(Vec3::new(0.74, 0.59, 0.32));
            let cast = ((upwind - y) / (step * 5.)).clamp(0., 1.);
            upwind = std::mem::replace(previous, y.max(upwind) - 0.74 * step);
            let (trees, rock) = world.map_or((0., 0.), |m| {
                let l = m.land(
                    (i as f64 + 0.5) * f64::from(step),
                    (j as f64 + 0.5) * f64::from(step),
                );
                (l.tree_density.min(1.), l.rock)
            });
            let lit = (light * 0.85 + 0.36 - cast * 0.17).clamp(0., 1.);
            let snow = Vec3::new(104., 139., 171.).lerp(Vec3::new(255., 253., 243.), lit);
            let crag = Vec3::new(56., 77., 104.).lerp(Vec3::new(184., 185., 182.), lit);
            let glade = Vec3::new(48., 90., 99.).lerp(Vec3::new(154., 188., 167.), lit);
            let color = snow
                .lerp(crag, rock * 0.81)
                .lerp(glade, trees.sqrt() * 0.94);
            // Contour thickness in pixels, independent of the incline.
            let level = (y / spacing).round();
            let distance = (y - level * spacing).abs();
            let rise = (fine.x.abs() + fine.z.abs()) * step;
            let major = level as i32 % 4 == 0;
            let ink = if major { 0.45 } else { 0.24 };
            let contour = (1. - distance / rise.max(0.01)).clamp(0., 1.)
                * ink
                * (rise / 0.10).min(1.)
                * (spacing / (rise * 3.).max(0.01)).min(1.);
            let c = color.lerp(Vec3::new(38., 68., 87.), contour);
            let c = if horseshoe
                && let Some(m) = world
                && let Some(water) = firn_sim::terrain::Terrain::water(
                    m,
                    (i as f64 + 0.5) * f64::from(step),
                    (j as f64 + 0.5) * f64::from(step),
                ) {
                lake(water.depth as f32)
            } else {
                c
            };
            pixels.push(Color32::from_rgb(c.x as u8, c.y as u8, c.z as u8));
        }
    }
    // The same individual trees that are reachable on skis. Small paired
    // strokes keep the forest edge and isolated trees visible at high zoom.
    if let Some(m) = world {
        for tree in m.trees().iter().filter(|t| t.is_whole()) {
            let x = (tree.position.x / f64::from(step)) as usize;
            let z = (tree.position.z / f64::from(step)) as usize;
            if x + 1 < w && z + 1 < h {
                let k = z * w + x;
                pixels[k] = pixels[k].gamma_multiply(0.94).to_opaque();
                pixels[k + 1 + w] = Color32::from_rgb(72, 115, 117);
            }
        }
    }
    ColorImage::new([w, h], pixels)
}

#[test]
fn lake_shelves_are_lighter_than_deep_water() {
    let shallow = lake(0.5);
    let deep = lake(32.);
    assert!(shallow.y > deep.y && deep.z > deep.y && deep.y > deep.x);
    assert_eq!(lake(48.), deep);
}
