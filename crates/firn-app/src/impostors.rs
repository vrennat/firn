//! Pictures of the conifers for those far away: 64 of each shape, from the horizon all
//! round up to straight above. `objects.wgsl` turns them to the viewer and blends the
//! nearest ones, so that a tree does not jump from one to the next as the skier passes.

use crate::{
    materials::{Foliage, drift_at, needles},
    mesh::{PropMat, PropMesh},
    models,
    render::Gpu,
};
use glam::{Mat2, Vec2, Vec3, Vec3Swizzles};
use wgpu::{util::DeviceExt, *};

const WIDTH: usize = 64;
const HEIGHT: usize = 128;
/// Down to 4 by 8 points, for the trees at the end of the valley.
const MIPS: u32 = 5;
/// The pictures are taken from the corners of a grid with so many to a side.
const GRID: usize = 8;
/// Height of the middle of a picture and half its size, for a tree 1 high.
const MIDDLE: f32 = 0.46;
const HALF: Vec2 = Vec2::new(0.34, 0.58);
/// How far below the snow a tree is still in its picture. On a slope the snow falls away
/// from its foot, and with all of its roots it would seem to hang in the air.
const ROOTS: f32 = -0.09;

/// A point of a picture: the root of the colour, how much of the point the tree covers,
/// its normal times the light that reaches into the crown, and the snow on it. All of them
/// are times the cover, so that the gaps between needles do not count in an average.
type Point = [f32; 8];

/// Where the picture in a corner of the grid is taken from. The outer corners are the
/// horizon, and the four in the middle look down on the top.
fn from(ix: usize, iy: usize) -> Vec3 {
    let [a, b] = [ix, iy].map(|i| i as f32 / (GRID - 1) as f32 * 2. - 1.);
    let [x, z] = [(a + b) / 2., (a - b) / 2.];
    Vec3::new(x, 1. - x.abs() - z.abs(), z).normalize()
}

/// A tree seen from `dir`, twice as large as it is kept.
fn draw(mesh: &PropMesh, dir: Vec3, foliage: &[Foliage], drift: &[[u8; 4]]) -> Vec<Point> {
    let [width, height] = [WIDTH * 2, HEIGHT * 2];
    let size = Vec2::new(width as f32, height as f32);
    let right = Vec3::Y.cross(dir).normalize();
    let up = dir.cross(right);
    let mut points = vec![Point::default(); width * height];
    let mut depth = vec![f32::NEG_INFINITY; width * height];
    for tri in mesh.indices.as_chunks::<3>().0 {
        let v = tri.map(|i| &mesh.vertices[i as usize]);
        let [a, b, c] = v.map(|v| {
            let q = Vec3::from(v.position) - Vec3::Y * MIDDLE;
            let at = Vec2::new(q.dot(right), q.dot(up)) / HALF * 0.5 + 0.5;
            (at * size).extend(q.dot(dir))
        });
        let across = Mat2::from_cols((b - a).xy(), (c - a).xy());
        let winding = across.determinant();
        if winding.abs() < 1e-4 {
            continue;
        }
        let inverse = across.inverse();
        let [left, low] = <[f32; 2]>::from(a.min(b).min(c).xy()).map(|v| v as usize);
        let far = a.max(b).max(c).xy().ceil().min(size);
        let [end, high] = <[f32; 2]>::from(far).map(|v| v as usize);
        let [.., mat, card] = v[0].meta;
        let is = |m: PropMat| mat == f32::from(m as u8);
        let color = Vec3::from_slice(&v[0].color);
        let holds = v[0].color[3].max(0.);
        for y in low..high {
            for x in left..end {
                let q = inverse * (Vec2::new(x as f32, y as f32) + 0.5 - a.xy());
                let w = Vec3::new(1. - q.x - q.y, q.x, q.y);
                if w.min_element() < 0. {
                    continue;
                }
                let mix = |of: [f32; 3]| w.dot(of.into());
                let i = y * width + x;
                let z = mix([a.z, b.z, c.z]);
                if z <= depth[i] || mix(v.map(|v| v.position[1])) < ROOTS {
                    continue;
                }
                let mut n = [0, 1, 2].map(|k| mix(v.map(|v| v.normal[k])));
                let open = mix(v.map(|v| v.meta[0]));
                let uv = || [0, 1].map(|k| mix(v.map(|v| v.uv[k])));
                // As in `painted`, as far as it does not depend on the light.
                let (color, snow, open) = if is(PropMat::Foliage) {
                    let [u, v] = uv();
                    let (needle, there, snow) = needles(&foliage[card as usize], u, v);
                    if there < 0.38 {
                        continue;
                    }
                    // Cards have two sides.
                    if Vec3::from(n).dot(dir) < 0. {
                        n = n.map(|n| -n);
                    }
                    let t = ((n[1] + 0.15) / 0.7).clamp(0., 1.);
                    let deep = (open / 0.4).clamp(0., 1.);
                    let tint = (0.82 + 1.8 * color) * deep * deep * (3. - 2. * deep);
                    (needle * tint, snow * t * t * (3. - 2. * t), open)
                } else if is(PropMat::Snow) {
                    let [u, v] = uv();
                    let Some(light) = drift_at(drift, u, v) else {
                        continue;
                    };
                    let open = open * light;
                    // Match the green backs of the two-sided boughs in painted.
                    let green = Vec3::new(0.012, 0.074, 0.056);
                    if winding < 0. || holds == 0. {
                        n = Vec3::NEG_Y.into();
                        (green, 0., open * 0.68)
                    } else {
                        (green, (0.62 + n[1]).clamp(0., 1.), open)
                    }
                } else {
                    let bark = is(PropMat::Bark);
                    let (tint, share) = if bark {
                        (Vec3::new(0.88, 0.81, 0.76), 0.84)
                    } else {
                        (Vec3::ONE, 1.)
                    };
                    (color * tint, holds * (n[1] + 0.62).max(0.), open * share)
                };
                depth[i] = z;
                let [r, g, b] = color.map(f32::sqrt).into();
                let n = Vec3::from(n).normalize_or(Vec3::Y) * open.clamp(0.45, 1.);
                let [nx, ny, nz] = (n * 0.5 + 0.5).into();
                points[i] = [r, g, b, 1., nx, ny, nz, snow.min(1.)];
            }
        }
    }
    points
}

/// The same at half the size. `keep` is how much of a thin twig stays: with plain averages
/// one would see more and more through a tree the farther off it is.
fn halve(points: &[Point], width: usize, keep: f32) -> Vec<Point> {
    let half = width / 2;
    let point = |i: usize| {
        let at = i / half * 2 * width + i % half * 2;
        let four = [at, at + 1, at + width, at + width + 1].map(|i| points[i]);
        let sum: Point = std::array::from_fn(|k| four.iter().map(|p| p[k]).sum());
        let most = four.iter().map(|p| p[3]).fold(0., f32::max);
        let grow = 1. - keep + 4. * keep * most / sum[3].max(1e-6);
        sum.map(|v| v * grow / 4.)
    };
    (0..points.len() / 4).map(point).collect()
}

/// Colour and cover in the left half of every picture, the rest in the right half. Two
/// textures would be one more than a browser allows, and so would 384 layers.
pub fn atlas(g: &Gpu, foliage: &[Foliage], drift: &[[u8; 4]]) -> TextureView {
    let mut data: Vec<u8> = vec![];
    let views = GRID * GRID;
    for shape in 0..3 {
        // The last mesh and its picture share every spray and snow edge.
        let tree = models::prop(shape, 2);
        for i in 0..views {
            let mut points = draw(&tree, from(i % GRID, i / GRID), foliage, drift);
            let mut width = WIDTH * 2;
            for mip in 0..MIPS {
                points = halve(&points, width, if mip == 0 { 0. } else { 0.25 });
                width /= 2;
                for row in points.chunks(width) {
                    for part in [0..4, 4..8] {
                        let bytes = row.iter().flat_map(|p| &p[part.clone()]);
                        data.extend(bytes.map(|v| (v * 255.).round() as u8));
                    }
                }
            }
        }
    }
    let texture = g.device.create_texture_with_data(
        &g.queue,
        &TextureDescriptor {
            label: Some("far conifers"),
            size: Extent3d {
                width: 2 * WIDTH as u32,
                height: HEIGHT as u32,
                depth_or_array_layers: 3 * views as u32,
            },
            mip_level_count: MIPS,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba8Unorm,
            usage: TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        util::TextureDataOrder::LayerMajor,
        &data,
    );
    texture.create_view(&Default::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_far_tree_fits_its_pictures_and_has_needles_and_snow() {
        let foliage = crate::materials::foliage();
        let drift = crate::materials::spruce_snow();
        for shape in 0..3 {
            let mesh = models::prop(shape, 2);
            let card = models::prop(shape, 3);
            // Leave two transparent texels for filtering on either side.
            let limit = HALF.x * (card.vertices[0].position[0].abs() - 4. / WIDTH as f32);
            for v in &mesh.vertices {
                let [x, y, z] = v.position;
                assert!(x.hypot(z) < limit && (y - MIDDLE).abs() < HALF.y || y < ROOTS);
            }
            // On the horizon, half way up and from above.
            for (ix, iy) in [(0, 0), (2, 7), (5, 6), (3, 4)] {
                let points = halve(&draw(&mesh, from(ix, iy), &foliage, &drift), WIDTH * 2, 0.);
                let many = |of: &dyn Fn(f32) -> bool| {
                    (points.iter().filter(|p| p[3] > 0.5 && of(p[7] / p[3]))).count()
                };
                let [snowy, green] = [many(&|snow| snow > 0.7), many(&|snow| snow < 0.3)];
                assert!(
                    snowy > 40 && green > 40,
                    "{shape} from {ix},{iy}: {snowy} {green}"
                );
            }
        }
    }

    #[test]
    fn projected_snow_and_gaps_survive_simplification() {
        let foliage = crate::materials::foliage();
        let drift = crate::materials::spruce_snow();
        for shape in 0..3 {
            let meshes = [0, 1, 2].map(|level| models::prop(shape, level));
            for (x, y) in [
                (0, 0),
                (2, 0),
                (4, 0),
                (7, 0),
                (7, 3),
                (7, 5),
                (7, 7),
                (1, 3),
            ] {
                let dir = from(x, y);
                let pictures = meshes
                    .each_ref()
                    .map(|mesh| halve(&draw(mesh, dir, &foliage, &drift), 2 * WIDTH, 0.));
                let measure = |image: &[Point]| {
                    let cover = image.iter().map(|p| p[3]).sum::<f32>();
                    let snow = image.iter().map(|p| p[7]).sum::<f32>() / cover;
                    (cover, snow)
                };
                let (close, white) = measure(&pictures[0]);
                for (level, image) in pictures.iter().enumerate().skip(1) {
                    let (cover, snow) = measure(image);
                    // Count missing needles and filled holes separately from
                    // snow so one cannot compensate for losing the other.
                    let changed = image
                        .iter()
                        .zip(&pictures[0])
                        .map(|(a, b)| (a[3] - b[3]).abs())
                        .sum::<f32>()
                        / close;
                    let ratio = cover / close;
                    assert!(
                        (0.77..1.18).contains(&ratio)
                            && changed < 0.38
                            && (snow - white).abs() < 0.10,
                        "{shape} mesh {level} view {x},{y}: cover {ratio}, change {changed}, snow {snow} vs {white}"
                    );
                }
            }
        }
    }
}
