//! Bake the three highest-detail crowns from sixteen azimuths. Store the
//! view normal (scaled by interior crown openness) and material, so changing
//! sun direction needs no rebake.
use crate::{mesh::PropMesh, models, render::*};
use glam::{Mat2, Vec2, Vec3, Vec3Swizzles};
use wgpu::*;

const W: usize = 224;
const H: usize = 384;
const STEPS: usize = 16;
pub const WIDTH: f32 = 0.68;
pub const HEIGHT: f32 = 1.2;

pub fn layer(shape: usize, angle: f32) -> f32 {
    let a = (angle * (STEPS as f32 / std::f32::consts::TAU)).round() as i32;
    (shape * STEPS + a.rem_euclid(STEPS as i32) as usize) as f32
}
fn bake(mesh: &PropMesh, angle: f32) -> Vec<[u8; 4]> {
    let rot = Mat2::from_angle(angle);
    let rotate = |v: Vec3| {
        let xz = rot * v.xz();
        Vec3::new(xz.x, v.y, xz.y)
    };
    let mut pixels = vec![[0; 4]; W * H];
    let mut depth = vec![f32::INFINITY; W * H];
    for tri in mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = [0, 1, 2].map(|i| {
            let p = rotate(mesh.vertices[tri[i] as usize].position.into());
            Vec3::new(
                (p.x / WIDTH + 0.5) * W as f32,
                (p.y + 0.1) / HEIGHT * H as f32,
                p.z,
            )
        });
        let origin = a.xy();
        let m = Mat2::from_cols((b - a).xy(), (c - a).xy());
        if m.determinant().abs() < 1e-5 {
            continue;
        }
        let inv = m.inverse();
        let lo = a.min(b).min(c).floor().as_uvec3();
        let hi = a.max(b).max(c).ceil().as_uvec3();
        let v = &mesh.vertices[tri[0] as usize];
        let unit_n = rotate(v.normal.into()).normalize_or_zero();
        let mat = if v.color[3] > 0.9 {
            255
        } else if v.color[0] > 0.1 {
            64
        } else {
            128
        };
        for y in lo.y..hi.y.min(H as u32) {
            for x in lo.x..hi.x.min(W as u32) {
                let q = inv * (Vec2::new(x as f32, y as f32) + 0.5 - origin);
                if q.min_element() < 0. || q.x + q.y > 1. {
                    continue;
                }
                let z = a.z + q.x * (b.z - a.z) + q.y * (c.z - a.z);
                let i = y as usize * W + x as usize;
                if z < depth[i] {
                    depth[i] = z;
                    let height_t = ((y as f32 / H as f32) * HEIGHT - 0.1).clamp(0., 1.);
                    let ao = if mat == 128 {
                        (0.56 + 0.25 * height_t + 0.23 * (-z / 0.15).clamp(-0.25, 1.0))
                            .clamp(0.52, 1.0)
                    } else {
                        (0.86 + 0.14 * height_t).clamp(0.86, 1.0)
                    };
                    let n = unit_n * (ao * 127.) + 128.;
                    pixels[i] = [n.x as u8, n.y as u8, n.z as u8, mat];
                }
            }
        }
    }
    pixels
}
pub fn atlas(g: &Gpu) -> TextureView {
    let t = texture(
        &g.device,
        "relightable conifers",
        W as u32,
        H as u32,
        (3 * STEPS) as u32,
        TextureFormat::Rgba8Unorm,
        1,
        TextureUsages::COPY_DST | TextureUsages::TEXTURE_BINDING,
    );
    for shape in 0..3 {
        let tree = models::prop(shape, 0);
        for i in 0..STEPS {
            let angle = i as f32 * std::f32::consts::TAU / STEPS as f32;
            g.queue.write_texture(
                TexelCopyTextureInfo {
                    origin: Origin3d {
                        x: 0,
                        y: 0,
                        z: (shape * STEPS + i) as u32,
                    },
                    ..t.as_image_copy()
                },
                bytemuck::cast_slice(&bake(&tree, angle)),
                TexelCopyBufferLayout {
                    bytes_per_row: Some(W as u32 * 4),
                    ..Default::default()
                },
                Extent3d {
                    depth_or_array_layers: 1,
                    ..t.size()
                },
            );
        }
    }
    t.create_view(&Default::default())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn views_wrap_and_have_needles_and_snow() {
        for i in 0..3 {
            let mesh = models::prop(i, 0);
            for j in 0..STEPS {
                let a = j as f32 * std::f32::consts::TAU / STEPS as f32;
                assert_eq!(layer(i, a - std::f32::consts::TAU), (i * STEPS + j) as f32);
                let pixels = bake(&mesh, a);
                for id in [0, 128, 255] {
                    assert!(pixels.iter().filter(|p| p[3] == id).count() > 100);
                }
            }
        }
    }
}
