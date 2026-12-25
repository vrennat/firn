//! Bake the three highest-detail conifer crowns as 8x8 hemispherical octahedral
//! impostors (64 views per tree covering all azimuths and elevations from horizon
//! to top-down). Stores tree-local normal (scaled by interior crown openness) and
//! material, so relighting and elevated ski-slope viewing need no rebake.

use crate::{
    materials::sample_foliage_cpu,
    mesh::{PropMat, PropMesh},
    models,
    render::*,
};
use glam::{Mat2, Vec2, Vec3, Vec3Swizzles};
use wgpu::*;

const SIZE: usize = 128;
pub const OCT: usize = 8;
pub const VIEWS: usize = OCT * OCT;
/// Tree-local vertical center and bounding half-extent of the orthographic billboard.
pub const CENTER_Y: f32 = 0.48;
pub const RADIUS: f32 = 0.62;

/// Maps an 8x8 octahedral grid cell `(ix, iy)` to a unit direction in the upper hemisphere (`y >= 0`).
pub fn oct_dir(ix: usize, iy: usize) -> Vec3 {
    let u = (ix as f32 + 0.5) / OCT as f32;
    let v = (iy as f32 + 0.5) / OCT as f32;
    let a = u * 2.0 - 1.0;
    let b = v * 2.0 - 1.0;
    let px = 0.5 * (a + b);
    let pz = 0.5 * (a - b);
    let py = (1.0 - px.abs() - pz.abs()).max(0.0);
    Vec3::new(px, py, pz).normalize_or(Vec3::Y)
}

/// Maps a tree-local direction toward the camera (`y >= 0`) to its nearest 8x8 octahedral layer index.
pub fn oct_layer(shape: usize, dir: Vec3) -> f32 {
    let d = Vec3::new(dir.x, dir.y.max(0.0), dir.z).normalize_or(Vec3::Y);
    let l1 = (d.x.abs() + d.y + d.z.abs()).max(1e-5);
    let px = d.x / l1;
    let pz = d.z / l1;
    let u = (0.5 * (px + pz) + 0.5).clamp(0.0, 0.9999);
    let v = (0.5 * (px - pz) + 0.5).clamp(0.0, 0.9999);
    let ix = ((u * OCT as f32).floor() as usize).min(OCT - 1);
    let iy = ((v * OCT as f32).floor() as usize).min(OCT - 1);
    (shape * VIEWS + iy * OCT + ix) as f32
}

/// Orthonormal billboard basis `(right, up)` for viewing from direction `dir` (matching `objects.wgsl`).
fn view_basis(dir: Vec3) -> (Vec3, Vec3) {
    let up_ref = if dir.y > 0.995 { Vec3::Z } else { Vec3::Y };
    let right = up_ref.cross(dir).normalize_or(Vec3::X);
    let up = dir.cross(right).normalize_or(Vec3::Y);
    (right, up)
}

fn bake_view(mesh: &PropMesh, dir: Vec3, foliage_masks: &[Vec<[u8; 2]>]) -> Vec<[u8; 4]> {
    let (right, up) = view_basis(dir);
    let center = Vec3::new(0.0, CENTER_Y, 0.0);
    let mut pixels = vec![[0u8; 4]; SIZE * SIZE];
    let mut depth = vec![f32::INFINITY; SIZE * SIZE];
    let inv_2r = 0.5 / RADIUS;

    for tri in mesh.indices.as_chunks::<3>().0 {
        let vs = [
            &mesh.vertices[tri[0] as usize],
            &mesh.vertices[tri[1] as usize],
            &mesh.vertices[tri[2] as usize],
        ];
        let proj = |v: &crate::mesh::PropVertex| {
            let q = Vec3::from(v.position) - center;
            let u = (q.dot(right) * inv_2r + 0.5) * SIZE as f32;
            let vy = (q.dot(up) * inv_2r + 0.5) * SIZE as f32;
            let z = -q.dot(dir); // smaller z = closer to camera along `dir`
            Vec3::new(u, vy, z)
        };
        let [a, b, c] = [proj(vs[0]), proj(vs[1]), proj(vs[2])];
        let origin = a.xy();
        let m = Mat2::from_cols((b - a).xy(), (c - a).xy());
        if m.determinant().abs() < 1e-4 {
            continue;
        }
        let inv = m.inverse();
        let lo = a.min(b).min(c).floor().max(Vec3::ZERO).as_uvec3();
        let hi = a
            .max(b)
            .max(c)
            .ceil()
            .min(Vec3::splat(SIZE as f32))
            .as_uvec3();
        let mat_id = (vs[0].meta[2] + 0.5) as u8;
        let is_foliage = mat_id == PropMat::Foliage as u8;
        let fol_layer = (vs[0].meta[3].round().clamp(0.0, 3.0)) as usize;
        let base_mat = if mat_id == PropMat::Snow as u8 || vs[0].color[3] > 0.85 {
            255u8
        } else if mat_id == PropMat::Bark as u8 && vs[0].color[0] > 0.08 {
            64u8
        } else {
            128u8
        };
        let n0 = Vec3::from(vs[0].normal);
        let n1 = Vec3::from(vs[1].normal);
        let n2 = Vec3::from(vs[2].normal);

        for y in lo.y..hi.y {
            for x in lo.x..hi.x {
                let q = inv * (Vec2::new(x as f32, y as f32) + 0.5 - origin);
                if q.min_element() < 0.0 || q.x + q.y > 1.0 {
                    continue;
                }
                let w0 = 1.0 - q.x - q.y;
                let z = a.z * w0 + b.z * q.x + c.z * q.y;
                let idx = y as usize * SIZE + x as usize;
                if z >= depth[idx] {
                    continue;
                }
                let mut mat = base_mat;
                if is_foliage {
                    let u = vs[0].uv[0] * w0 + vs[1].uv[0] * q.x + vs[2].uv[0] * q.y;
                    let v = vs[0].uv[1] * w0 + vs[1].uv[1] * q.x + vs[2].uv[1] * q.y;
                    let (alpha, snow) = sample_foliage_cpu(foliage_masks, fol_layer, u, v);
                    if alpha < 0.38 {
                        continue;
                    }
                    mat = if snow > 0.52 { 255 } else { 128 };
                }
                depth[idx] = z;
                let n = (n0 * w0 + n1 * q.x + n2 * q.y).normalize_or(Vec3::Y);
                let vert_ao = vs[0].meta[0] * w0 + vs[1].meta[0] * q.x + vs[2].meta[0] * q.y;
                let depth_ao = (0.76 + 0.28 * (-z / 0.20).clamp(-0.35, 1.0)).clamp(0.55, 1.0);
                let ao = (vert_ao * depth_ao).clamp(0.45, 1.0);
                let enc = n * (ao * 127.0) + 128.0;
                pixels[idx] = [
                    enc.x.clamp(0.0, 255.0) as u8,
                    enc.y.clamp(0.0, 255.0) as u8,
                    enc.z.clamp(0.0, 255.0) as u8,
                    mat,
                ];
            }
        }
    }
    pixels
}

pub fn atlas(g: &Gpu, foliage_masks: &[Vec<[u8; 2]>]) -> TextureView {
    let t = texture(
        &g.device,
        "octahedral conifers",
        SIZE as u32,
        SIZE as u32,
        (3 * VIEWS) as u32,
        TextureFormat::Rgba8Unorm,
        1,
        TextureUsages::COPY_DST | TextureUsages::TEXTURE_BINDING,
    );
    for shape in 0..3 {
        let tree = models::prop(shape, 0);
        for iy in 0..OCT {
            for ix in 0..OCT {
                let dir = oct_dir(ix, iy);
                let layer = (shape * VIEWS + iy * OCT + ix) as u32;
                g.queue.write_texture(
                    TexelCopyTextureInfo {
                        origin: Origin3d {
                            x: 0,
                            y: 0,
                            z: layer,
                        },
                        ..t.as_image_copy()
                    },
                    bytemuck::cast_slice(&bake_view(&tree, dir, foliage_masks)),
                    TexelCopyBufferLayout {
                        bytes_per_row: Some(SIZE as u32 * 4),
                        ..Default::default()
                    },
                    Extent3d {
                        depth_or_array_layers: 1,
                        ..t.size()
                    },
                );
            }
        }
    }
    t.create_view(&Default::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn views_wrap_and_have_needles_and_snow() {
        let masks = crate::materials::foliage_cpu_masks();
        for shape in 0..3 {
            let mesh = models::prop(shape, 0);
            // Sample horizon, mid-slope, and near-top-down octahedral cells.
            for (ix, iy) in [(0, 0), (3, 3), (4, 4), (7, 2), (2, 7)] {
                let dir = oct_dir(ix, iy);
                assert_eq!(
                    oct_layer(shape, dir),
                    (shape * VIEWS + iy * OCT + ix) as f32
                );
                let pixels = bake_view(&mesh, dir, &masks);
                for id in [0u8, 128, 255] {
                    assert!(
                        pixels.iter().filter(|p| p[3] == id).count() > 40,
                        "shape {shape} cell ({ix},{iy}) missing mat {id}"
                    );
                }
            }
        }
    }
}
