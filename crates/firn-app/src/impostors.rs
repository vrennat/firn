//! Bake the three highest-detail conifer crowns as 8x8 hemispherical octahedral
//! impostors (64 grid-vertex views per tree covering horizon to top-down).
//!
//! Stores two mipmapped 2D texture arrays:
//! - `albedo`: linear snow-free surface pigment RGB + smooth coverage alpha.
//! - `detail`: tree-local normal scaled by vertex AO in RGB + continuous snow cover in A.
//!
//! At draw time `objects.wgsl` blends the 3 nearest octahedral grid vertices with
//! barycentric weights and central-plane UV projection so views transition smoothly
//! without angle snapping, bark halos, or brightness shifts.

use crate::{
    materials::sample_foliage_cpu,
    mesh::{PropMat, PropMesh},
    models,
    render::Gpu,
};
use glam::{Mat2, Vec2, Vec3, Vec3Swizzles};
use wgpu::*;

pub const WIDTH: usize = 64;
pub const HEIGHT: usize = 128;
const MIPS: u32 = 5; // 128x128 packed (64x128 albedo + 64x128 detail) -> 8x8 (4x8 each)
const SSAA: usize = 2;
pub const OCT: usize = 8;
pub const VIEWS: usize = OCT * OCT;
/// Tree-local vertical center and tight bounding half-extents of the conifer billboard.
pub const CENTER_Y: f32 = 0.46;
pub const HALF_W: f32 = 0.34;
pub const HALF_H: f32 = 0.58;

/// Maps an 8x8 octahedral grid vertex `(ix, iy)` in `0..OCT` to a unit direction
/// in the upper hemisphere (`y >= 0`). Placing samples at grid corners (`ix / (OCT - 1)`)
/// spans the exact horizon (`py = 0`) and guarantees every upper-hemisphere view lies
/// inside a triangle of 3 baked views with continuous barycentric weights.
pub fn oct_dir(ix: usize, iy: usize) -> Vec3 {
    let u = ix as f32 / (OCT - 1) as f32;
    let v = iy as f32 / (OCT - 1) as f32;
    let a = u * 2.0 - 1.0;
    let b = v * 2.0 - 1.0;
    let px = 0.5 * (a + b);
    let pz = 0.5 * (a - b);
    let py = (1.0 - px.abs() - pz.abs()).max(0.0);
    Vec3::new(px, py, pz).normalize_or(Vec3::Y)
}

/// Maps a tree-local direction (`y >= 0`) to its 3 nearest octahedral grid vertices and
/// barycentric weights (matching `objects.wgsl`).
#[cfg(test)]
pub fn oct_blend(dir: Vec3) -> ([(usize, usize); 3], [f32; 3]) {
    let d = Vec3::new(dir.x, dir.y.max(0.0), dir.z).normalize_or(Vec3::Y);
    let l1 = (d.x.abs() + d.y + d.z.abs()).max(1e-5);
    let px = d.x / l1;
    let pz = d.z / l1;
    let u = (0.5 * (px + pz) + 0.5).clamp(0.0, 1.0);
    let v = (0.5 * (px - pz) + 0.5).clamp(0.0, 1.0);
    let gx = u * (OCT - 1) as f32;
    let gy = v * (OCT - 1) as f32;
    let ix = (gx.floor() as usize).min(OCT - 2);
    let iy = (gy.floor() as usize).min(OCT - 2);
    let fx = gx - ix as f32;
    let fy = gy - iy as f32;
    if fx + fy <= 1.0 {
        (
            [(ix, iy), (ix + 1, iy), (ix, iy + 1)],
            [1.0 - fx - fy, fx, fy],
        )
    } else {
        (
            [(ix + 1, iy + 1), (ix + 1, iy), (ix, iy + 1)],
            [fx + fy - 1.0, 1.0 - fy, 1.0 - fx],
        )
    }
}

/// Orthonormal billboard basis `(right, up)` for viewing from direction `dir` (matching `objects.wgsl`).
fn view_basis(dir: Vec3) -> (Vec3, Vec3) {
    let up_ref = if dir.y > 0.995 { Vec3::Z } else { Vec3::Y };
    let right = up_ref.cross(dir).normalize_or(Vec3::X);
    let up = dir.cross(right).normalize_or(Vec3::Y);
    (right, up)
}

#[inline]
fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn byte(x: f32) -> u8 {
    (x.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[derive(Clone, Copy, Default)]
struct Sample {
    hit: bool,
    rgb: [f32; 3],
    n_ao: Vec3,
    snow: f32,
}

/// Dilate valid RGB/detail values into adjacent transparent pixels so linear filtering
/// and mipmap generation never bleed black or zero normals into silhouette edges.
fn dilate(albedo: &mut [[u8; 4]], detail: &mut [[u8; 4]], w: usize, h: usize) {
    let mut valid: Vec<bool> = albedo.iter().map(|p| p[3] > 0).collect();
    for _ in 0..3 {
        let prev_a = albedo.to_vec();
        let prev_d = detail.to_vec();
        let prev_v = valid.clone();
        for y in 0..h {
            for x in 0..w {
                let idx = y * w + x;
                if prev_v[idx] {
                    continue;
                }
                let mut a_sum = [0u32; 3];
                let mut d_sum = [0u32; 4];
                let mut count = 0u32;
                for dy in -1isize..=1 {
                    let ny = y as isize + dy;
                    if ny < 0 || ny >= h as isize {
                        continue;
                    }
                    for dx in -1isize..=1 {
                        let nx = x as isize + dx;
                        if nx < 0 || nx >= w as isize {
                            continue;
                        }
                        let ni = ny as usize * w + nx as usize;
                        if prev_v[ni] {
                            for k in 0..3 {
                                a_sum[k] += u32::from(prev_a[ni][k]);
                            }
                            for k in 0..4 {
                                d_sum[k] += u32::from(prev_d[ni][k]);
                            }
                            count += 1;
                        }
                    }
                }
                if count > 0 {
                    albedo[idx] = [
                        (a_sum[0] / count) as u8,
                        (a_sum[1] / count) as u8,
                        (a_sum[2] / count) as u8,
                        0,
                    ];
                    detail[idx] = [
                        (d_sum[0] / count) as u8,
                        (d_sum[1] / count) as u8,
                        (d_sum[2] / count) as u8,
                        (d_sum[3] / count) as u8,
                    ];
                    valid[idx] = true;
                }
            }
        }
    }
}

fn bake_view(
    mesh: &PropMesh,
    dir: Vec3,
    foliage_masks: &[Vec<[u8; 5]>],
) -> (Vec<[u8; 4]>, Vec<[u8; 4]>) {
    let bw = WIDTH * SSAA;
    let bh = HEIGHT * SSAA;
    let (right, up) = view_basis(dir);
    let center = Vec3::new(0.0, CENTER_Y, 0.0);
    let mut buf = vec![Sample::default(); bw * bh];
    let mut depth = vec![f32::INFINITY; bw * bh];
    let inv_w = 0.5 / HALF_W;
    let inv_h = 0.5 / HALF_H;

    for tri in mesh.indices.as_chunks::<3>().0 {
        let vs = [
            &mesh.vertices[tri[0] as usize],
            &mesh.vertices[tri[1] as usize],
            &mesh.vertices[tri[2] as usize],
        ];
        let proj = |v: &crate::mesh::PropVertex| {
            let q = Vec3::from(v.position) - center;
            let u = (q.dot(right) * inv_w + 0.5) * bw as f32;
            let vy = (q.dot(up) * inv_h + 0.5) * bh as f32;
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
        let lo = a.min(b).min(c).floor().max(Vec3::ZERO);
        let hi = a
            .max(b)
            .max(c)
            .ceil()
            .min(Vec3::new(bw as f32, bh as f32, f32::INFINITY));
        let lo_x = lo.x as usize;
        let lo_y = lo.y as usize;
        let hi_x = (hi.x as usize).min(bw);
        let hi_y = (hi.y as usize).min(bh);
        if lo_x >= hi_x || lo_y >= hi_y {
            continue;
        }
        let mat_id = (vs[0].meta[2] + 0.5) as u8;
        let is_foliage = mat_id == PropMat::Foliage as u8;
        let is_snow = mat_id == PropMat::Snow as u8 || vs[0].color[3] > 0.85;
        let is_bark = mat_id == PropMat::Bark as u8;
        let fol_layer = (vs[0].meta[3].round().clamp(0.0, 3.0)) as usize;
        let n0 = Vec3::from(vs[0].normal);
        let n1 = Vec3::from(vs[1].normal);
        let n2 = Vec3::from(vs[2].normal);
        let vc = vs[0].color;

        for y in lo_y..hi_y {
            let py = y as f32 + 0.5;
            for x in lo_x..hi_x {
                let q = inv * (Vec2::new(x as f32 + 0.5, py) - origin);
                if q.min_element() < 0.0 || q.x + q.y > 1.0 {
                    continue;
                }
                let w0 = 1.0 - q.x - q.y;
                // Keep enough root to ground trees on steep downhill slopes while clipping
                // the deepest buried flare so the tilted billboard stays anchored.
                let wy = vs[0].position[1] * w0 + vs[1].position[1] * q.x + vs[2].position[1] * q.y;
                if wy < -0.09 {
                    continue;
                }
                let z = a.z * w0 + b.z * q.x + c.z * q.y;
                let idx = y * bw + x;
                if z >= depth[idx] {
                    continue;
                }
                let mut n = (n0 * w0 + n1 * q.x + n2 * q.y).normalize_or(Vec3::Y);
                let vert_ao = vs[0].meta[0] * w0 + vs[1].meta[0] * q.x + vs[2].meta[0] * q.y;
                let (rgb, snow, ao) = if is_foliage {
                    let u = vs[0].uv[0] * w0 + vs[1].uv[0] * q.x + vs[2].uv[0] * q.y;
                    let v = vs[0].uv[1] * w0 + vs[1].uv[1] * q.x + vs[2].uv[1] * q.y;
                    let (fa_rgb, alpha, fd_snow) =
                        sample_foliage_cpu(foliage_masks, fol_layer, u, v);
                    if alpha < 0.38 {
                        continue;
                    }
                    // Match `objects.wgsl`: flip two-sided foliage normals toward the viewer.
                    if n.dot(dir) < 0.0 {
                        n = -n;
                    }
                    let rgb = [
                        fa_rgb[0] * (0.82 + 0.18 * vc[0] * 10.0),
                        fa_rgb[1] * (0.82 + 0.18 * vc[1] * 10.0),
                        fa_rgb[2] * (0.82 + 0.18 * vc[2] * 10.0),
                    ];
                    let snow = fd_snow * smoothstep(-0.15, 0.55, n.y);
                    (rgb, snow, vert_ao.clamp(0.45, 1.0))
                } else if is_snow {
                    // Store bare pine under-color in albedo and normal-weighted snow cover in detail.w
                    // so per-tree shedding reveals pine and side views match LOD 0 brightness.
                    let snow = (0.78 + 0.22 * n.y.clamp(0.0, 1.0)).clamp(0.0, 1.0);
                    (
                        [0.012, 0.074, 0.056],
                        snow,
                        (vert_ao * 0.92).clamp(0.45, 1.0),
                    )
                } else if is_bark {
                    let rgb = [vc[0] * 0.88, vc[1] * 0.81, vc[2] * 0.76];
                    let snow = (vc[3].max(0.0) * (0.42 + n.y + 0.20)).clamp(0.0, 1.0);
                    (rgb, snow, (vert_ao * 0.84).clamp(0.45, 1.0))
                } else {
                    let rgb = [vc[0], vc[1], vc[2]];
                    let snow = (vc[3].max(0.0) * (0.42 + n.y + 0.20)).clamp(0.0, 1.0);
                    (rgb, snow, vert_ao.clamp(0.45, 1.0))
                };
                depth[idx] = z;
                buf[idx] = Sample {
                    hit: true,
                    rgb,
                    n_ao: n * ao,
                    snow,
                };
            }
        }
    }

    // Resolve 2x2 SSAA into smooth coverage + hit-averaged albedo, normal*ao, and snow.
    let mut albedo = vec![[0u8; 4]; WIDTH * HEIGHT];
    let mut detail = vec![[128u8, 128, 128, 0]; WIDTH * HEIGHT];
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let mut hits = 0u32;
            let mut rgb = [0.0f32; 3];
            let mut n_ao = Vec3::ZERO;
            let mut snow = 0.0f32;
            for sy in 0..SSAA {
                for sx in 0..SSAA {
                    let s = buf[(y * SSAA + sy) * bw + (x * SSAA + sx)];
                    if s.hit {
                        hits += 1;
                        for k in 0..3 {
                            rgb[k] += s.rgb[k];
                        }
                        n_ao += s.n_ao;
                        snow += s.snow;
                    }
                }
            }
            let idx = y * WIDTH + x;
            if hits > 0 {
                let inv = 1.0 / hits as f32;
                let alpha = hits as f32 / (SSAA * SSAA) as f32;
                let na = n_ao * inv;
                albedo[idx] = [
                    byte(rgb[0] * inv),
                    byte(rgb[1] * inv),
                    byte(rgb[2] * inv),
                    byte(alpha),
                ];
                detail[idx] = [
                    byte(na.x * 0.5 + 0.5),
                    byte(na.y * 0.5 + 0.5),
                    byte(na.z * 0.5 + 0.5),
                    byte(snow * inv),
                ];
            }
        }
    }
    dilate(&mut albedo, &mut detail, WIDTH, HEIGHT);
    (albedo, detail)
}

fn downsample_pair(
    src_a: &[[u8; 4]],
    src_d: &[[u8; 4]],
    w: usize,
    h: usize,
) -> (Vec<[u8; 4]>, Vec<[u8; 4]>) {
    let hw = (w / 2).max(1);
    let hh = (h / 2).max(1);
    let mut out_a = vec![[0u8; 4]; hw * hh];
    let mut out_d = vec![[128u8, 128, 128, 0]; hw * hh];
    for y in 0..hh {
        for x in 0..hw {
            let coords = [
                (x * 2, y * 2),
                ((x * 2 + 1).min(w - 1), y * 2),
                (x * 2, (y * 2 + 1).min(h - 1)),
                ((x * 2 + 1).min(w - 1), (y * 2 + 1).min(h - 1)),
            ];
            let mut rgb = [0.0f32; 3];
            let mut det = [0.0f32; 4];
            let mut w_sum = 0.0f32;
            let mut a_sum = 0.0f32;
            let mut a_max = 0.0f32;
            for (sx, sy) in coords {
                let i = sy * w + sx;
                let ca = src_a[i];
                let cd = src_d[i];
                let a = f32::from(ca[3]) / 255.0;
                a_sum += a;
                a_max = a_max.max(a);
                let wt = a + 0.01;
                for k in 0..3 {
                    rgb[k] += f32::from(ca[k]) * wt;
                }
                for k in 0..4 {
                    det[k] += f32::from(cd[k]) * wt;
                }
                w_sum += wt;
            }
            // Coverage-preserving alpha so distant impostors keep full silhouette density.
            let a = ((a_sum * 0.25) * 0.75 + a_max * 0.25).clamp(0.0, 1.0);
            let oi = y * hw + x;
            out_a[oi] = [
                (rgb[0] / w_sum).round().clamp(0.0, 255.0) as u8,
                (rgb[1] / w_sum).round().clamp(0.0, 255.0) as u8,
                (rgb[2] / w_sum).round().clamp(0.0, 255.0) as u8,
                byte(a),
            ];
            out_d[oi] = [
                (det[0] / w_sum).round().clamp(0.0, 255.0) as u8,
                (det[1] / w_sum).round().clamp(0.0, 255.0) as u8,
                (det[2] / w_sum).round().clamp(0.0, 255.0) as u8,
                (det[3] / w_sum).round().clamp(0.0, 255.0) as u8,
            ];
        }
    }
    (out_a, out_d)
}

/// Pack `albedo` (left half) and `detail` (right half) side by side into one `2*w x h`
/// slice so both live inside a single `2DArray` binding within WebGPU's 16-texture and
/// 256-layer default limits.
fn pack_side_by_side(albedo: &[[u8; 4]], detail: &[[u8; 4]], w: usize, h: usize) -> Vec<[u8; 4]> {
    let mut out = vec![[0u8; 4]; 2 * w * h];
    for y in 0..h {
        let a_row = &albedo[y * w..(y + 1) * w];
        let d_row = &detail[y * w..(y + 1) * w];
        let dst = &mut out[y * (2 * w)..(y + 1) * (2 * w)];
        dst[..w].copy_from_slice(a_row);
        dst[w..].copy_from_slice(d_row);
    }
    out
}

pub fn atlas(g: &Gpu, foliage_masks: &[Vec<[u8; 5]>]) -> TextureView {
    let tex = g.device.create_texture(&TextureDescriptor {
        label: Some("octahedral conifers"),
        size: Extent3d {
            width: (WIDTH * 2) as u32,
            height: HEIGHT as u32,
            depth_or_array_layers: (3 * VIEWS) as u32,
        },
        dimension: TextureDimension::D2,
        format: TextureFormat::Rgba8Unorm,
        mip_level_count: MIPS,
        sample_count: 1,
        usage: TextureUsages::COPY_DST | TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    for shape in 0..3 {
        let tree = models::prop(shape, 0);
        for iy in 0..OCT {
            for ix in 0..OCT {
                let dir = oct_dir(ix, iy);
                let layer = (shape * VIEWS + iy * OCT + ix) as u32;
                let (mut cur_a, mut cur_d) = bake_view(&tree, dir, foliage_masks);
                let (mut w, mut h) = (WIDTH, HEIGHT);
                for mip in 0..MIPS {
                    let packed = pack_side_by_side(&cur_a, &cur_d, w, h);
                    g.queue.write_texture(
                        TexelCopyTextureInfo {
                            texture: &tex,
                            mip_level: mip,
                            origin: Origin3d {
                                x: 0,
                                y: 0,
                                z: layer,
                            },
                            aspect: TextureAspect::All,
                        },
                        bytemuck::cast_slice(&packed),
                        TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some((w * 2) as u32 * 4),
                            rows_per_image: None,
                        },
                        Extent3d {
                            width: (w * 2) as u32,
                            height: h as u32,
                            depth_or_array_layers: 1,
                        },
                    );
                    if mip + 1 < MIPS {
                        (cur_a, cur_d) = downsample_pair(&cur_a, &cur_d, w, h);
                        w = (w / 2).max(1);
                        h = (h / 2).max(1);
                    }
                }
            }
        }
    }
    tex.create_view(&TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2Array),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn views_wrap_and_have_needles_and_snow() {
        let masks = crate::materials::foliage_cpu_masks();
        for shape in 0..3 {
            let mesh = models::prop(shape, 0);
            // Verify every above-ground vertex fits cleanly inside the tight impostor bounds.
            let center = Vec3::new(0.0, CENTER_Y, 0.0);
            for v in &mesh.vertices {
                if v.position[1] < -0.09 {
                    continue;
                }
                let q = Vec3::from(v.position) - center;
                assert!(
                    q.xz().length() <= HALF_W,
                    "shape {shape} vertex radial {:.3} exceeds HALF_W {HALF_W}",
                    q.xz().length()
                );
                assert!(
                    q.y.abs() <= HALF_H,
                    "shape {shape} vertex y {:.3} exceeds HALF_H {HALF_H}",
                    q.y.abs()
                );
            }
            // Sample horizon, mid-slope, and near-top-down octahedral vertices.
            for (ix, iy) in [(0, 0), (3, 3), (4, 4), (7, 2), (2, 7)] {
                let dir = oct_dir(ix, iy);
                let (cells, weights) = oct_blend(dir);
                let sum: f32 = weights.iter().sum();
                assert!((sum - 1.0).abs() < 1e-5);
                let mut hit_self = false;
                for (c, w) in cells.iter().zip(weights) {
                    if *c == (ix, iy) && w > 0.99 {
                        hit_self = true;
                    }
                }
                assert!(
                    hit_self,
                    "cell ({ix},{iy}) did not map back to itself: {cells:?} {weights:?}"
                );
                let (albedo, detail) = bake_view(&mesh, dir, &masks);
                let opaque = albedo.iter().filter(|p| p[3] >= 128).count();
                let snowy = albedo
                    .iter()
                    .zip(detail.iter())
                    .filter(|(a, d)| a[3] >= 128 && d[3] >= 180)
                    .count();
                let green = albedo
                    .iter()
                    .zip(detail.iter())
                    .filter(|(a, d)| a[3] >= 128 && d[3] < 80)
                    .count();
                assert!(
                    opaque > 400,
                    "shape {shape} cell ({ix},{iy}) too sparse: {opaque}"
                );
                assert!(
                    snowy > 80,
                    "shape {shape} cell ({ix},{iy}) missing snow: {snowy}"
                );
                assert!(
                    green > 80,
                    "shape {shape} cell ({ix},{iy}) missing needles: {green}"
                );
            }
        }
    }
}
