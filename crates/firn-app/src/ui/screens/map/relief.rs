//! Drape detailed hill shading and contours over the place chooser's relief.
//! Keep the texture on the GPU between turns of the map.
use super::*;
use crate::ui::relief::Relief;
use crate::{game::places::Place, ride::Hill};
use egui::{ColorImage, TextureHandle, TextureOptions};
use glam::Vec3;
use std::sync::Arc;

/// Both textures and the matching ground geometry are built at load.
pub(crate) struct Charts {
    full: Arc<ColorImage>,
    disc: Arc<ColorImage>,
    details: Arc<park::Details>,
}

#[derive(Clone)]
pub(super) struct Sheet {
    id: &'static str,
    pub model: Arc<Relief>,
    pub texture: TextureHandle,
    pub details: Arc<park::Details>,
}

pub(super) fn sheet(ctx: &egui::Context, game: &GameSession) -> Sheet {
    cached(ctx, game, egui::Id::unique("mountain_sheet"), |images| {
        &images.full
    })
}

pub(super) fn disc(ctx: &egui::Context, game: &GameSession) -> Sheet {
    cached(ctx, game, egui::Id::unique("disc_sheet"), |images| {
        &images.disc
    })
}

fn cached(
    ctx: &egui::Context,
    game: &GameSession,
    key: egui::Id,
    select: fn(&Charts) -> &Arc<ColorImage>,
) -> Sheet {
    let id = game.ride.place();
    if let Some(sheet) = ctx.data(|data| data.get_temp::<Sheet>(key))
        && sheet.id == id
    {
        return sheet;
    }
    let place = game.mapped_place();
    let image = select(chart(place, &game.ride.hill)).clone();
    let texture = ctx.load_texture(
        "mountain relief",
        egui::ImageData::Color(image),
        TextureOptions::LINEAR,
    );
    // Retain just the last sheet, even after touring every resort.
    let sheet = Sheet {
        id: &place.id,
        texture,
        details: chart(place, &game.ride.hill).details.clone(),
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

// Both maps use the same terrain samples. Bake them together on the loading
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

fn chart<'a>(place: &'a Place, hill: &Hill) -> &'a Charts {
    place.chart.get_or_init(|| raster(place, hill))
}

pub(super) const PAPER: Color32 = Color32::from_rgb(244, 240, 223);

fn raster(place: &Place, hill: &Hill) -> Charts {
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
    let floors = world.map(|world| trails::paint(place, world, w, h, step));
    let spacing = spacing(place);
    let horseshoe = place.id == "horseshoe";
    let mut pixels = Vec::with_capacity(w * h);
    let mut disc = Vec::with_capacity(w * h);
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
            let snow = Vec3::new(111., 143., 168.).lerp(Vec3::new(240., 241., 229.), lit);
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
            let c = color.lerp(Vec3::new(38., 68., 87.), contour * 0.65);
            let c = if let Some(floors) = &floors {
                floors[j * w + i].shade(c, lit, contour)
            } else {
                c
            };
            // Preserve the landforms without letting outcrops and contour
            // ticks compete with the paths at riding speed.
            let small = Vec3::new(164., 186., 202.)
                .lerp(Vec3::new(249., 249., 241.), lit)
                .lerp(crag, rock * 0.33)
                .lerp(glade, trees.sqrt() * 0.69)
                .lerp(Vec3::new(38., 68., 87.), contour * 0.3);
            let (c, small) = if horseshoe
                && let Some(m) = world
                && let Some(water) = firn_sim::terrain::Terrain::water(
                    m,
                    (i as f64 + 0.5) * f64::from(step),
                    (j as f64 + 0.5) * f64::from(step),
                ) {
                let water = lake(water.depth as f32);
                (water, water)
            } else {
                (c, small)
            };
            disc.push(Color32::from_rgb(
                small.x as u8,
                small.y as u8,
                small.z as u8,
            ));
            let edge = i.min(w - 1 - i).min(j.min(h - j));
            let c = if edge < 3 {
                Vec3::new(88., 112., 122.)
            } else {
                Vec3::new(244., 240., 223.).lerp(c, ((edge - 3) as f32 / 32.).min(1.))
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
                disc[k] = disc[k].gamma_multiply(0.91).to_opaque();
                pixels[k] = pixels[k].gamma_multiply(0.94).to_opaque();
                pixels[k + 1 + w] = Color32::from_rgb(72, 115, 100);
                if x > 5 && z > 6 && x + 6 < w && (x + z * 9).is_multiple_of(7) {
                    for (row, half) in [0, 1, 1, 2, 1, 2, 3].into_iter().enumerate() {
                        for i in -half..=half {
                            pixels[(z + row - 6) * w + x.wrapping_add_signed(i)] = if i < 0 {
                                Color32::from_rgb(71, 119, 102)
                            } else {
                                Color32::from_rgb(30, 75, 69)
                            };
                        }
                    }
                }
            }
        }
    }
    drop(floors);
    // Ease the gridded boundary of clearings before inking the banks.
    let mut row = vec![Color32::TRANSPARENT; w];
    for j in 1..h - 1 {
        let mut prev = disc[j * w];
        for (i, above) in row.iter_mut().enumerate().take(w - 1).skip(1) {
            let k = j * w + i;
            let c = disc[k];
            let neighbours = [
                prev,
                disc[k + 1],
                if j == 1 { disc[i] } else { *above },
                disc[k + w],
            ];
            let smooth = |ch: fn(Color32) -> u8| {
                let n: u16 = neighbours.map(|v| u16::from(ch(v))).iter().sum();
                ((n + u16::from(ch(c)) * 4) / 8) as u8
            };
            *above = c;
            prev = c;
            disc[k] = Color32::from_rgb(smooth(|c| c.r()), smooth(|c| c.g()), smooth(|c| c.b()));
        }
    }
    let details = Arc::new(park::Details::new(place, hill));
    details.bands.bake(place, hill, &mut disc, w, step);
    Charts {
        details,
        full: Arc::new(ColorImage::new([w, h], pixels)),
        disc: Arc::new(ColorImage::new([w, h], disc)),
    }
}

#[test]
fn lake_shelves_are_lighter_than_deep_water() {
    let shallow = lake(0.5);
    let deep = lake(32.);
    assert!(shallow.y > deep.y && deep.z > deep.y && deep.y > deep.x);
    assert_eq!(lake(48.), deep);
}
