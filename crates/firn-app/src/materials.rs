//! Startup-baked procedural PBR material array and alpha-tested foliage card atlas.
//!
//! Keeps Firn 100% self-contained in Rust (zero external binary textures, tiny WASM
//! footprint) while giving trees, rocks, ice and alpine architecture full mipmapped
//! albedo, tangent-space normals, roughness, cavity AO, snow masks and translucency.

use crate::render::Gpu;
use wgpu::*;

const SIZE: usize = 256;
const MIPS: u32 = 7; // 256 -> 128 -> 64 -> 32 -> 16 -> 8 -> 4
pub const PBR_LAYERS: u32 = 8;
pub const FOLIAGE_LAYERS: u32 = 4;

pub struct Materials {
    pub pbr_albedo: TextureView,
    pub pbr_detail: TextureView,
    pub foliage_albedo: TextureView,
    pub foliage_detail: TextureView,
    pub repeat: Sampler,
    /// For the pictures of far trees.
    pub foliage: Vec<Foliage>,
    pub drift: Vec<[u8; 4]>,
}

impl Materials {
    pub fn new(g: &Gpu) -> Self {
        let mut pbr_a = Vec::with_capacity(PBR_LAYERS as usize);
        let mut pbr_d = Vec::with_capacity(PBR_LAYERS as usize);
        for layer in 0..PBR_LAYERS {
            let (a, d) = bake_pbr(layer);
            pbr_a.push(a);
            pbr_d.push(d);
        }
        let foliage = foliage();
        let (mut fol_a, fol_d): (Vec<_>, Vec<_>) = foliage.iter().cloned().unzip();
        // One more silhouette in the same cutout atlas, without a detail layer.
        fol_a.push(spruce_snow());

        let pbr_albedo = upload_array(g, "pbr albedo", &pbr_a, false);
        let pbr_detail = upload_array(g, "pbr detail", &pbr_d, false);
        let foliage_albedo = upload_array(g, "foliage albedo", &fol_a, true);
        let foliage_detail = upload_array(g, "foliage detail", &fol_d, false);

        let repeat = g.device.create_sampler(&SamplerDescriptor {
            label: Some("pbr repeat"),
            address_mode_u: AddressMode::Repeat,
            address_mode_v: AddressMode::Repeat,
            min_filter: FilterMode::Linear,
            mag_filter: FilterMode::Linear,
            mipmap_filter: MipmapFilterMode::Linear,
            anisotropy_clamp: 4,
            ..Default::default()
        });

        Self {
            pbr_albedo,
            pbr_detail,
            foliage_albedo,
            foliage_detail,
            repeat,
            foliage,
            drift: fol_a.pop().expect("snow cutout"),
        }
    }
}

/// Colour and cover, then normal, snow and how light shines through, of a spray of needles.
pub type Foliage = (Vec<[u8; 4]>, Vec<[u8; 4]>);

/// The sprays, one for each layer.
pub fn foliage() -> Vec<Foliage> {
    (0..FOLIAGE_LAYERS).map(bake_foliage).collect()
}

fn texel(u: f32, v: f32) -> usize {
    let [x, y] = [u, v].map(|v| (v.clamp(0., 1.) * (SIZE - 1) as f32).round() as usize);
    y * SIZE + x
}

/// Open sky between lobes of a snow pad uses the same cutout as the mesh.
pub fn drift_at(drift: &[[u8; 4]], u: f32, v: f32) -> Option<f32> {
    let [_, _, light, cover] = drift[texel(u, v)];
    (cover >= 97).then_some(f32::from(light) / 255.)
}

/// Colour, cover and snow at a place on a spray.
pub fn needles((albedo, detail): &Foliage, u: f32, v: f32) -> (glam::Vec3, f32, f32) {
    let i = texel(u, v);
    let [r, g, b, there] = albedo[i].map(|v| f32::from(v) / 255.);
    (
        glam::Vec3::new(r, g, b),
        there,
        f32::from(detail[i][2]) / 255.,
    )
}

fn upload_array(
    g: &Gpu,
    label: &str,
    layers: &[Vec<[u8; 4]>],
    alpha_preserve: bool,
) -> TextureView {
    let tex = g.device.create_texture(&TextureDescriptor {
        label: Some(label),
        size: Extent3d {
            width: SIZE as u32,
            height: SIZE as u32,
            depth_or_array_layers: layers.len() as u32,
        },
        dimension: TextureDimension::D2,
        format: TextureFormat::Rgba8Unorm,
        mip_level_count: MIPS,
        sample_count: 1,
        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (z, base) in layers.iter().enumerate() {
        let mut current = base.clone();
        let mut side = SIZE;
        for mip in 0..MIPS {
            g.queue.write_texture(
                TexelCopyTextureInfo {
                    texture: &tex,
                    mip_level: mip,
                    origin: Origin3d {
                        x: 0,
                        y: 0,
                        z: z as u32,
                    },
                    aspect: TextureAspect::All,
                },
                bytemuck::cast_slice(&current),
                TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * side as u32),
                    rows_per_image: None,
                },
                Extent3d {
                    width: side as u32,
                    height: side as u32,
                    depth_or_array_layers: 1,
                },
            );
            if mip + 1 < MIPS {
                current = downsample(&current, side, alpha_preserve);
                side /= 2;
            }
        }
    }
    tex.create_view(&TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2Array),
        ..Default::default()
    })
}

fn downsample(src: &[[u8; 4]], side: usize, alpha_preserve: bool) -> Vec<[u8; 4]> {
    let half = side / 2;
    let mut out = vec![[0u8; 4]; half * half];
    for y in 0..half {
        for x in 0..half {
            let p = [
                src[(y * 2) * side + x * 2],
                src[(y * 2) * side + x * 2 + 1],
                src[(y * 2 + 1) * side + x * 2],
                src[(y * 2 + 1) * side + x * 2 + 1],
            ];
            if alpha_preserve {
                // Coverage-preserving mip for alpha-tested foliage cards so distant crowns don't thin out.
                let mut rgb = [0.0f32; 3];
                let mut w_sum = 0.0f32;
                let mut a_sum = 0.0f32;
                let mut a_max = 0.0f32;
                for c in p {
                    let a = f32::from(c[3]) / 255.0;
                    a_sum += a;
                    a_max = a_max.max(a);
                    let w = a + 0.01;
                    for k in 0..3 {
                        rgb[k] += f32::from(c[k]) * w;
                    }
                    w_sum += w;
                }
                let a = ((a_sum * 0.25) * 0.72 + a_max * 0.28).clamp(0.0, 1.0);
                out[y * half + x] = [
                    (rgb[0] / w_sum).round().clamp(0.0, 255.0) as u8,
                    (rgb[1] / w_sum).round().clamp(0.0, 255.0) as u8,
                    (rgb[2] / w_sum).round().clamp(0.0, 255.0) as u8,
                    (a * 255.0).round() as u8,
                ];
            } else {
                let mut avg = [0u32; 4];
                for c in p {
                    for k in 0..4 {
                        avg[k] += u32::from(c[k]);
                    }
                }
                out[y * half + x] = avg.map(|v| ((v + 2) / 4) as u8);
            }
        }
    }
    out
}

#[inline]
fn hash2(x: i32, y: i32, seed: u32) -> f32 {
    let mut n = (x as u32)
        .wrapping_mul(0x9e37_79b1)
        .wrapping_add((y as u32).wrapping_mul(0x85eb_ca77))
        .wrapping_add(seed.wrapping_mul(0xc2b2_ae3d));
    n = (n ^ (n >> 15)).wrapping_mul(0x2c1b_3c6d);
    n = (n ^ (n >> 12)).wrapping_mul(0x297a_2d39);
    ((n ^ (n >> 15)) >> 8) as f32 / 16_777_216.0
}

/// Seamless tileable value noise with integer periods `px`, `py`.
#[inline]
fn tnoise(u: f32, v: f32, px: i32, py: i32, seed: u32) -> f32 {
    let x = u * px as f32;
    let y = v * py as f32;
    let ix = x.floor() as i32;
    let iy = y.floor() as i32;
    let fx = x - ix as f32;
    let fy = y - iy as f32;
    let sx = fx * fx * (3.0 - 2.0 * fx);
    let sy = fy * fy * (3.0 - 2.0 * fy);
    let at = |dx: i32, dy: i32| hash2((ix + dx).rem_euclid(px), (iy + dy).rem_euclid(py), seed);
    let a = at(0, 0) + (at(1, 0) - at(0, 0)) * sx;
    let b = at(0, 1) + (at(1, 1) - at(0, 1)) * sx;
    a + (b - a) * sy
}

#[inline]
fn fbm(u: f32, v: f32, px: i32, py: i32, seed: u32) -> f32 {
    0.52 * tnoise(u, v, px, py, seed)
        + 0.28 * tnoise(u, v, px * 2, py * 2, seed + 17)
        + 0.14 * tnoise(u, v, px * 4, py * 4, seed + 39)
        + 0.06 * tnoise(u, v, px * 8, py * 8, seed + 71)
}

/// Seamless tileable Voronoi edge distance (0 on cell border, 1 in cell center) + cell ID.
fn voronoi(u: f32, v: f32, px: i32, py: i32, seed: u32) -> (f32, f32) {
    let x = u * px as f32;
    let y = v * py as f32;
    let ix = x.floor() as i32;
    let iy = y.floor() as i32;
    let mut d1 = 9.0f32;
    let mut d2 = 9.0f32;
    let mut id = 0.0f32;
    for dy in -1..=1 {
        for dx in -1..=1 {
            let cx = (ix + dx).rem_euclid(px);
            let cy = (iy + dy).rem_euclid(py);
            let rx = ix as f32 + dx as f32 + hash2(cx, cy, seed) * 0.8 + 0.1;
            let ry = iy as f32 + dy as f32 + hash2(cx, cy, seed + 13) * 0.8 + 0.1;
            let d = (rx - x).hypot(ry - y);
            if d < d1 {
                d2 = d1;
                d1 = d;
                id = hash2(cx, cy, seed + 29);
            } else if d < d2 {
                d2 = d;
            }
        }
    }
    ((d2 - d1).clamp(0.0, 1.0), id)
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

/// Bake one tileable PBR layer: `(albedo_rgba, detail[nx, ny, roughness, ao])`.
fn bake_pbr(layer: u32) -> (Vec<[u8; 4]>, Vec<[u8; 4]>) {
    let mut height = vec![0.0f32; SIZE * SIZE];
    let mut albedo = vec![[128u8; 4]; SIZE * SIZE];
    let mut rough = vec![0.7f32; SIZE * SIZE];
    let mut ao = vec![1.0f32; SIZE * SIZE];
    let inv = 1.0 / SIZE as f32;

    for y in 0..SIZE {
        let v = (y as f32 + 0.5) * inv;
        for x in 0..SIZE {
            let u = (x as f32 + 0.5) * inv;
            let i = y * SIZE + x;
            match layer {
                // 0: Furrowed conifer bark
                0 => {
                    let warp = (tnoise(u, v, 4, 8, 11) - 0.5) * 0.08;
                    let ridge = fbm(u + warp, v, 14, 4, 21);
                    let plate = (1.0 - (ridge * 2.0 - 1.0).abs()).powf(1.4);
                    let cross = tnoise(u, v, 12, 24, 33);
                    let h = (plate * 0.78 + cross * 0.22).clamp(0.0, 1.0);
                    let crack = smoothstep(0.18, 0.45, h);
                    let shade = 0.62 + 0.52 * crack + 0.16 * (cross - 0.5);
                    height[i] = h;
                    rough[i] = (0.94 - 0.14 * crack).clamp(0.6, 0.98);
                    ao[i] = 0.45 + 0.55 * crack;
                    albedo[i] = [
                        byte(shade * 0.96),
                        byte(shade * 0.88),
                        byte(shade * 0.82),
                        255,
                    ];
                }
                // 1: Oiled alpine larch timber planks (V-groove courses, cathedral grain, warm tone variance)
                1 => {
                    let planks = 8.0;
                    let pv = v * planks;
                    let row = pv.floor() as i32;
                    let fv = pv.fract();
                    // Crisp tongue-and-groove V-bevel seam between horizontal planks.
                    let seam = smoothstep(0.0, 0.08, fv) * smoothstep(0.0, 0.08, 1.0 - fv);
                    let shift = hash2(row, 3, 51);
                    // Occasional staggered vertical butt joint between boards.
                    let butt_u = (u * 2.0 + shift * 2.0).fract();
                    let butt =
                        smoothstep(0.0, 0.015, butt_u) * smoothstep(0.0, 0.015, 1.0 - butt_u);
                    let board_id = hash2(row, (u * 2.0 + shift * 2.0).floor() as i32, 81);
                    let warp = (fbm(u + shift, v * 0.5, 4, 8, 59) - 0.5) * 0.35;
                    let ring_wave = ((pv * 2.8 + warp * 9.0 + fbm(u + shift, v, 6, 24, 61) * 4.5)
                        * std::f32::consts::TAU)
                        .sin()
                        * 0.5
                        + 0.5;
                    let grain = fbm(u + shift, v * 0.35, 6, 36, 67);
                    let fine = tnoise(u + shift, v, 12, 64, 73);
                    let wood = 0.48 * grain + 0.32 * ring_wave + 0.20 * fine;
                    let bevel = seam * (0.45 + 0.55 * butt);
                    let h = bevel * (0.42 + 0.42 * wood + 0.16 * seam);
                    let board_tone = 0.78 + 0.34 * (board_id - 0.5);
                    let warmth = 0.94 + 0.12 * (board_id - 0.5);
                    let shade = board_tone * (0.76 + 0.34 * wood) * (0.48 + 0.52 * bevel);
                    height[i] = h;
                    rough[i] = (0.80 - 0.20 * wood + 0.14 * (1.0 - bevel)).clamp(0.45, 0.96);
                    ao[i] = 0.42 + 0.58 * bevel;
                    albedo[i] = [
                        byte(shade * 1.04 * warmth),
                        byte(shade * 0.92),
                        byte(shade * 0.78 / warmth),
                        255,
                    ];
                }
                // 2: Alpine granite / fractured stratified cliff stone (domain-warped strata + fine fractures)
                2 => {
                    let wx = (fbm(u, v, 4, 4, 97) - 0.5) * 0.22;
                    let wy = (fbm(u, v, 4, 4, 103) - 0.5) * 0.18;
                    let strata = fbm(u + wx + 0.18 * v, v * 1.0 + wy, 6, 16, 113);
                    let joint = fbm(u + wy * 0.8, v - wx * 0.6, 12, 6, 119);
                    let grit = fbm(u, v, 24, 24, 127);
                    let fine = tnoise(u, v, 48, 48, 137);
                    // Crisp dipping rock ledges + occasional thin fracture crevices (never uniform cobblestone).
                    let ledge = (1.0 - (strata * 2.0 - 1.0).abs()).powf(1.6);
                    let fissure = smoothstep(0.03, 0.14, (joint - 0.52).abs());
                    let h = (fissure * (0.38 + 0.36 * ledge + 0.18 * grit + 0.08 * fine))
                        .clamp(0.0, 1.0);
                    let mineral =
                        0.84 + 0.26 * (strata - 0.5) + 0.22 * (grit - 0.5) + 0.10 * (fine - 0.5);
                    let shade = mineral * (0.76 + 0.24 * fissure);
                    height[i] = h;
                    rough[i] = (0.88 - 0.24 * grit + 0.08 * (1.0 - fissure)).clamp(0.42, 0.96);
                    ao[i] = 0.64 + 0.36 * fissure * (0.65 + 0.35 * ledge);
                    albedo[i] = [
                        byte(shade * 0.96),
                        byte(shade * 0.95),
                        byte(shade * 0.98),
                        255,
                    ];
                }
                // 3: Coursed alpine fieldstone & dressed granite ashlar masonry
                3 => {
                    // Irregular coursed heights (alternating narrow & tall alpine stone courses).
                    let rows = 10.0;
                    let v_warp = v + (tnoise(u, v, 8, 8, 141) - 0.5) * 0.014;
                    let rv = v_warp * rows;
                    let ri = rv.floor() as i32;
                    let fv = rv.fract();
                    // Vary stone count per course (4..6) so masonry looks hand-laid, never brick-grid.
                    let r_mod = ri.rem_euclid(10);
                    let cols = match r_mod {
                        0 | 5 => 4.0,
                        2 | 7 => 6.0,
                        _ => 5.0,
                    };
                    let row_off = hash2(r_mod, 11, 151);
                    let ru = (u + row_off) * cols;
                    let ci = ru.floor() as i32;
                    let fu = ru.fract();
                    let j = (fbm(u, v, 16, 16, 149) - 0.5) * 0.11;
                    let mu =
                        smoothstep(0.015, 0.075, fu + j) * smoothstep(0.015, 0.075, 1.0 - fu - j);
                    let mv =
                        smoothstep(0.025, 0.11, fv + j) * smoothstep(0.025, 0.11, 1.0 - fv - j);
                    let block = mu * mv;
                    let stone_id = hash2(ci.rem_euclid(cols as i32), r_mod, 163);
                    let hue_id = hash2(ci.rem_euclid(cols as i32), r_mod + 19, 173);
                    let tex = fbm(u, v, 20, 20, 179);
                    let chip = tnoise(u, v, 40, 40, 191);
                    let face_bevel = (block * (0.58 + 0.28 * tex + 0.14 * chip)).clamp(0.0, 1.0);
                    height[i] = face_bevel;
                    rough[i] = (0.90 - 0.18 * block * tex + 0.08 * (1.0 - block)).clamp(0.54, 0.98);
                    ao[i] = 0.50 + 0.50 * block;
                    // Subtle warm buff granite / cool slate mineral mix, warm recessed lime mortar.
                    let stone_val = 0.72 + 0.34 * (stone_id - 0.5) + 0.22 * (tex - 0.5);
                    let warm = 0.94 + 0.14 * (hue_id - 0.5);
                    let mortar = 0.52 + 0.08 * chip;
                    let r_ch = mortar * (1.0 - block) + stone_val * warm * block;
                    let g_ch = mortar * 0.98 * (1.0 - block) + stone_val * 0.97 * block;
                    let b_ch = mortar * 0.94 * (1.0 - block)
                        + stone_val * (1.02 - 0.10 * (hue_id - 0.5)) * block;
                    albedo[i] = [byte(r_ch), byte(g_ch), byte(b_ch), 255];
                }
                // 4: Glacial ice facets & internal veins
                4 => {
                    let (ve, vid) = voronoi(u, v, 5, 7, 211);
                    let vein = 1.0 - smoothstep(0.0, 0.08, ve);
                    let frost = fbm(u, v, 12, 12, 223);
                    let h = (0.35 + 0.45 * ve + 0.20 * frost).clamp(0.0, 1.0);
                    let shade = 0.86 + 0.16 * (vid - 0.5) + 0.28 * vein;
                    height[i] = h;
                    rough[i] = (0.10 + 0.22 * vein + 0.12 * frost).clamp(0.06, 0.45);
                    ao[i] = 0.82 + 0.18 * (1.0 - vein * 0.5);
                    albedo[i] = [
                        byte(shade * 0.88),
                        byte(shade * 0.96),
                        byte(shade * 1.04),
                        255,
                    ];
                }
                // 5: Brushed / weathered steel & rust
                5 => {
                    let brush = fbm(u, v, 4, 48, 251);
                    let pit = fbm(u, v, 12, 12, 263);
                    let rust = smoothstep(0.56, 0.78, pit);
                    let h = (0.55 + 0.25 * brush - 0.25 * rust).clamp(0.0, 1.0);
                    let shade = 0.86 + 0.22 * (brush - 0.5) - 0.18 * rust;
                    height[i] = h;
                    rough[i] = (0.28 + 0.48 * rust + 0.14 * (1.0 - brush)).clamp(0.18, 0.92);
                    ao[i] = 0.78 + 0.22 * h;
                    albedo[i] = [
                        byte(shade * (1.0 + 0.14 * rust)),
                        byte(shade * (0.98 - 0.14 * rust)),
                        byte(shade * (0.98 - 0.28 * rust)),
                        255,
                    ];
                }
                // 6: Alpine wood shingles / standing-seam roof
                6 => {
                    let rows = 8.0;
                    let cols = 8.0;
                    let rv = v * rows;
                    let ri = rv.floor() as i32;
                    let ru = u * cols + if ri % 2 != 0 { 0.5 } else { 0.0 };
                    let ci = ru.floor() as i32;
                    let fv = rv.fract();
                    let fu = ru.fract();
                    let gap = smoothstep(0.0, 0.07, fu) * smoothstep(0.0, 0.07, 1.0 - fu);
                    let step_ao = smoothstep(0.0, 0.18, fv);
                    let id = hash2(ci.rem_euclid(cols as i32), ri.rem_euclid(rows as i32), 293);
                    let grain = tnoise(u, v, 16, 32, 307);
                    let h = gap * (0.25 + 0.65 * (1.0 - fv) + 0.10 * grain);
                    let shade = (0.78 + 0.26 * (id - 0.5) + 0.16 * (grain - 0.5))
                        * (0.52 + 0.48 * step_ao)
                        * (0.65 + 0.35 * gap);
                    height[i] = h;
                    rough[i] = (0.85 - 0.12 * grain).clamp(0.55, 0.96);
                    ao[i] = 0.42 + 0.58 * step_ao * gap;
                    albedo[i] = [byte(shade), byte(shade * 0.96), byte(shade * 0.92), 255];
                }
                // 7: Soft packed snow pillow micro-grain
                _ => {
                    let billow = fbm(u, v, 6, 6, 331);
                    let sparkle = tnoise(u, v, 32, 32, 347);
                    let h = (billow * 0.8 + sparkle * 0.2).clamp(0.0, 1.0);
                    let shade = 0.92 + 0.10 * (billow - 0.5);
                    height[i] = h;
                    rough[i] = (0.58 + 0.22 * sparkle).clamp(0.35, 0.90);
                    ao[i] = 0.82 + 0.18 * billow;
                    albedo[i] = [
                        byte(shade * 0.96),
                        byte(shade * 0.98),
                        byte(shade * 1.00),
                        255,
                    ];
                }
            }
        }
    }

    // Derive tangent-space normals from height field via periodic central differences.
    let strength = match layer {
        0 => 3.6, // bark
        1 => 2.4, // timber
        2 => 4.2, // crag stone
        3 => 3.8, // masonry
        4 => 2.8, // ice
        5 => 1.8, // metal
        6 => 3.2, // roof
        _ => 1.6, // snow
    };
    let mut detail = vec![[128u8, 128, 180, 255]; SIZE * SIZE];
    for y in 0..SIZE {
        let ym = (y + SIZE - 1) % SIZE;
        let yp = (y + 1) % SIZE;
        for x in 0..SIZE {
            let xm = (x + SIZE - 1) % SIZE;
            let xp = (x + 1) % SIZE;
            let dx = (height[y * SIZE + xp] - height[y * SIZE + xm]) * strength;
            let dy = (height[yp * SIZE + x] - height[ym * SIZE + x]) * strength;
            let inv_l = (dx * dx + dy * dy + 1.0).sqrt().recip();
            let nx = -dx * inv_l;
            let ny = -dy * inv_l;
            let i = y * SIZE + x;
            detail[i] = [
                byte(nx * 0.5 + 0.5),
                byte(ny * 0.5 + 0.5),
                byte(rough[i]),
                byte(ao[i]),
            ];
        }
    }
    (albedo, detail)
}

/// Overlapping loads on the spine and its two forks. The same surface gives
/// the cutout, the slope in red and green, and the shade between lobes in blue.
pub(crate) fn spruce_snow() -> Vec<[u8; 4]> {
    let mut relief = vec![0.; SIZE * SIZE];
    let mut texels = vec![[0; 4]; SIZE * SIZE];
    for y in 0..SIZE {
        let v = (y as f32 + 0.5) / SIZE as f32;
        for x in 0..SIZE {
            let u = (x as f32 + 0.5) / SIZE as f32;
            let curl = tnoise(u, v, 5, 7, 593) - 0.5;
            let grain = tnoise(u, v, 17, 23, 341) - 0.5;
            let across = u - 0.5 + 0.034 * curl;
            let along = v - 0.19 * across.abs() + 0.012 * grain;
            let dome = |a: f32, b: f32, width: f32, length: f32| {
                1. - ((across - a) / width).powi(2) - ((along - b) / length).powi(2)
            };
            let mut load = dome(0., 0.49, 0.22, 0.54);
            // Round the joins while keeping a shallow crease where two
            // pillows settle together. Shorter fingers trail off the end.
            for lobe in [
                dome(-0.16, 0.23, 0.20, 0.127),
                dome(0.17, 0.30, 0.20, 0.129),
                dome(-0.19, 0.52, 0.22, 0.135),
                dome(0.17, 0.59, 0.20, 0.122),
                dome(-0.12, 0.75, 0.15, 0.115),
                dome(0.07, 0.83, 0.14, 0.12),
            ] {
                let join = (0.5 - (load - lobe).abs()).max(0.);
                load = load.max(lobe) + 0.5 * join * join;
            }
            let depth = load.max(0.).sqrt();
            let i = y * SIZE + x;
            texels[i][3] = byte(smoothstep(-0.06, 0.06, load));
            texels[i][2] = byte(0.72 + 0.26 * depth);
            relief[i] = 0.085 * depth + 0.012 * curl + 0.003 * grain;
        }
    }
    for y in 0..SIZE {
        for x in 0..SIZE {
            let at = |x: usize, y: usize| relief[y * SIZE + x];
            let dx = at(x.saturating_sub(1), y) - at((x + 1).min(SIZE - 1), y);
            let dy = at(x, y.saturating_sub(1)) - at(x, (y + 1).min(SIZE - 1));
            let slope = glam::Vec3::new(dx, dy, 2. / SIZE as f32).normalize();
            let i = y * SIZE + x;
            texels[i][0] = byte(0.5 + 0.5 * slope.x);
            texels[i][1] = byte(0.5 + 0.5 * slope.y);
        }
    }
    texels
}

/// Bake one alpha-tested foliage card layer:
/// - `albedo`: `[r, g, b, alpha]`
/// - `detail`: `[nx, ny, snow_mask, translucency]`
fn bake_foliage(layer: u32) -> (Vec<[u8; 4]>, Vec<[u8; 4]>) {
    let mut albedo = vec![[0u8; 4]; SIZE * SIZE];
    let mut detail = vec![[128u8, 128, 0, 128]; SIZE * SIZE];
    let mut mask = vec![0.0f32; SIZE * SIZE];
    let mut snow_buf = vec![0.0f32; SIZE * SIZE];
    let mut stem_buf = vec![0.0f32; SIZE * SIZE];
    let mut trans_buf = vec![0.0f32; SIZE * SIZE];

    let mut paint_seg = |ax: f32,
                         ay: f32,
                         bx: f32,
                         by: f32,
                         r0: f32,
                         r1: f32,
                         is_stem: bool,
                         snow_w: f32,
                         trans: f32| {
        let min_x = ((ax.min(bx) - r0.max(r1)) * SIZE as f32).floor().max(0.0) as usize;
        let max_x = ((ax.max(bx) + r0.max(r1)) * SIZE as f32)
            .ceil()
            .min((SIZE - 1) as f32) as usize;
        let min_y = ((ay.min(by) - r0.max(r1)) * SIZE as f32).floor().max(0.0) as usize;
        let max_y = ((ay.max(by) + r0.max(r1)) * SIZE as f32)
            .ceil()
            .min((SIZE - 1) as f32) as usize;
        let abx = bx - ax;
        let aby = by - ay;
        let ab2 = (abx * abx + aby * aby).max(1e-6);
        for py in min_y..=max_y {
            let v = (py as f32 + 0.5) / SIZE as f32;
            for px in min_x..=max_x {
                let u = (px as f32 + 0.5) / SIZE as f32;
                let t = (((u - ax) * abx + (v - ay) * aby) / ab2).clamp(0.0, 1.0);
                let cx = ax + abx * t;
                let cy = ay + aby * t;
                let d = (u - cx).hypot(v - cy);
                let rad = r0 + (r1 - r0) * t;
                let cov = 1.0 - smoothstep(rad * 0.55, rad, d);
                if cov <= 0.001 {
                    continue;
                }
                let idx = py * SIZE + px;
                if cov > mask[idx] {
                    mask[idx] = cov;
                }
                if is_stem {
                    stem_buf[idx] = stem_buf[idx].max(cov);
                } else {
                    trans_buf[idx] = trans_buf[idx].max(cov * trans);
                }
                if snow_w > 0.0 {
                    snow_buf[idx] = snow_buf[idx].max(cov * snow_w);
                }
            }
        }
    };

    match layer {
        // 0: Bushy snow-dappled alpine spruce bough cluster (asymmetric organic shoots, no feather-oval)
        // 1: Airier stone-pine needle tufts
        // 2: Wind-scoured bare spruce bough (no snow)
        0..=2 => {
            let airy = layer == 1;
            let bare = layer == 2;
            // Slightly crooked woody central branchlet.
            let mid_x = 0.5 + (hash2(1, 2, 401 + layer) - 0.5) * 0.06;
            paint_seg(0.5, 0.03, mid_x, 0.48, 0.014, 0.008, true, 0.0, 0.0);
            paint_seg(
                mid_x,
                0.48,
                0.5 - (mid_x - 0.5) * 0.6,
                0.90,
                0.008,
                0.003,
                true,
                0.0,
                0.0,
            );

            // Forking side shoots grow in small bunches, with windows between
            // them. Offset successive attachments on opposite sides of the stem.
            let pairs = if airy { 8 } else { 10 };
            for i in 0..pairs {
                for side in [-1.0f32, 1.0] {
                    let seed = 419 + layer * 89 + u32::from(side > 0.) * 29;
                    let draw = |j| hash2(i, j, seed);
                    let t = (i as f32 + 0.18 + 0.5 * draw(1)) / pairs as f32;
                    let y0 = 0.065 + t * 0.77;
                    let x0 = 0.5 + (mid_x - 0.5) * (1.0 - (t * 2.0 - 1.0).abs());
                    let span = (if airy { 0.40 } else { 0.47 })
                        * (0.74 + 0.38 * draw(2))
                        * (1. - 0.63 * t * t);
                    let angle = side * (0.65 + 0.59 * draw(3) + 0.12 * (1. - t));
                    let dx = angle.sin() * span;
                    let dy = angle.cos() * span * 0.64;
                    for fork in 0..3 {
                        let (base, turn, long) = match fork {
                            0 => (0., 0., 1.),
                            1 => (0.27, -side * 0.57, 0.58),
                            _ => (0.45, side * 0.54, 0.44),
                        };
                        let angle = angle + turn + 0.24 * (draw(fork + 6) - 0.5);
                        let ax = x0 + base * dx;
                        let ay = y0 + base * dy;
                        let bx = (ax + angle.sin() * span * long).clamp(0.066, 0.934);
                        let by = (ay + angle.cos() * span * long * 0.64).min(0.935);
                        let size = if fork == 0 { 0.006 } else { 0.0035 };
                        paint_seg(ax, ay, bx, by, size, 0.002, true, 0., 0.);

                        let count = (43. * long) as i32;
                        for k in 0..count {
                            let rnd = |j| hash2(i * 181 + fork * 47 + k, j, seed);
                            let t = (k as f32 + rnd(10)) / count as f32;
                            let x = ax + (bx - ax) * t;
                            let y = ay + (by - ay) * t;
                            let ns = if k % 2 == 0 { -1. } else { 1. };
                            let tilt = angle + ns * (0.35 + 0.99 * rnd(11));
                            let len = (0.029 + 0.047 * rnd(12)) * (1. - 0.18 * t);
                            let snow = if bare {
                                0.
                            } else {
                                let frost = fbm(x, y, 7, 6, 613 + layer * 17);
                                0.87 * smoothstep(0.41, 0.72, frost)
                            };
                            paint_seg(
                                x,
                                y,
                                (x + tilt.sin() * len).clamp(0.015, 0.985),
                                (y + tilt.cos() * len * 0.74).clamp(0.015, 0.985),
                                0.0055,
                                0.0022,
                                false,
                                snow,
                                0.38 + 0.6 * rnd(13),
                            );
                        }
                    }
                }
            }
            // Irregular bushy terminal tip shoots.
            for k in 0..18 {
                let h = hash2(k, 9, 601 + layer);
                let a = (k as f32 / 17.0 - 0.5) * 1.9 + (h - 0.5) * 0.35;
                let len = 0.075 * (0.55 + 0.75 * h);
                paint_seg(
                    0.5,
                    0.88,
                    (0.5 + a.sin() * len).clamp(0.05, 0.95),
                    (0.88 + a.cos() * len * 0.75).clamp(0.05, 0.98),
                    0.0085,
                    0.0032,
                    false,
                    if bare { 0.0 } else { 0.45 * h },
                    0.85,
                );
            }
        }
        // 3: Winter birch / alder fine forked twigs with frost rime
        _ => {
            paint_seg(0.5, 0.04, 0.5, 0.92, 0.015, 0.004, true, 0.35, 0.15);
            for i in 0..10 {
                let t = 0.14 + 0.76 * (i as f32 / 9.0);
                let side = if i % 2 == 0 { 1.0f32 } else { -1.0 };
                let h = hash2(i, 1, 701);
                let len = (0.36 - 0.22 * t) * (0.75 + 0.45 * h);
                let ang = side * (0.52 + 0.35 * h);
                let ex = 0.5 + ang.sin() * len;
                let ey = t + ang.cos() * len * 0.85;
                paint_seg(0.5, t, ex, ey, 0.008, 0.0028, true, 0.55, 0.2);
                for k in 0..3 {
                    let kt = 0.35 + 0.25 * k as f32;
                    let mx = 0.5 + (ex - 0.5) * kt;
                    let my = t + (ey - t) * kt;
                    let sub_a = ang + (if k % 2 == 0 { 0.45 } else { -0.45 });
                    let sl = len * 0.42;
                    paint_seg(
                        mx,
                        my,
                        mx + sub_a.sin() * sl,
                        my + sub_a.cos() * sl * 0.85,
                        0.005,
                        0.002,
                        true,
                        0.68,
                        0.25,
                    );
                }
            }
        }
    }

    // Build albedo + pillowed snow mask + crisp normal map from the spray silhouette.
    let inv = 1.0 / SIZE as f32;
    for y in 0..SIZE {
        let v = (y as f32 + 0.5) * inv;
        for x in 0..SIZE {
            let u = (x as f32 + 0.5) * inv;
            let i = y * SIZE + x;
            let a = mask[i];
            let stem = stem_buf[i];
            let n = fbm(u, v, 12, 12, 809 + layer * 13);
            let sn = smoothstep(0.28, 0.72, snow_buf[i] + (n - 0.5) * 0.35) * a;
            let (r, g, b) = if layer == 3 {
                // Dark reddish-brown winter twigs frosted with rime.
                let base = [0.22 + 0.08 * n, 0.14 + 0.05 * n, 0.12 + 0.04 * n];
                (base[0], base[1], base[2])
            } else {
                // Rich deep spruce/pine needle greens with woody stem tint.
                // Waxy tips are pale, the old growth near the stem cooler and darker.
                let tip = trans_buf[i] * (0.54 + 0.46 * v);
                let green = [
                    0.012 + 0.027 * n + 0.034 * tip,
                    0.048 + 0.064 * n + 0.051 * tip,
                    0.027 + 0.035 * n + 0.011 * tip,
                ];
                let bark = [0.105, 0.060, 0.036];
                let st = (stem * 0.85).clamp(0.0, 1.0);
                (
                    green[0] * (1.0 - st) + bark[0] * st,
                    green[1] * (1.0 - st) + bark[1] * st,
                    green[2] * (1.0 - st) + bark[2] * st,
                )
            };
            albedo[i] = [byte(r), byte(g), byte(b), byte(a)];

            let xm = x.saturating_sub(1);
            let xp = (x + 1).min(SIZE - 1);
            let ym = y.saturating_sub(1);
            let yp = (y + 1).min(SIZE - 1);
            let h_at =
                |ix: usize, iy: usize| mask[iy * SIZE + ix] * 0.6 + snow_buf[iy * SIZE + ix] * 0.5;
            let dx = (h_at(xp, y) - h_at(xm, y)) * 2.2 + (u - 0.5) * 0.5;
            let dy = (h_at(x, yp) - h_at(x, ym)) * 2.2;
            let inv_l = (dx * dx + dy * dy + 1.0).sqrt().recip();
            detail[i] = [
                byte(-dx * inv_l * 0.5 + 0.5),
                byte(-dy * inv_l * 0.5 + 0.5),
                byte(sn),
                byte(trans_buf[i] * (1.0 - sn * 0.6)),
            ];
        }
    }
    (albedo, detail)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_snow_holds_together_down_the_middle_and_breaks_along_each_edge() {
        let mut pixels = spruce_snow();
        let mut side = SIZE;
        for mip in 0..=3 {
            let covered = |x: usize, y: usize| pixels[y * side + x][3] >= 97;
            assert!((0..side).all(|y| covered(side / 2, y)));
            for x in [side / 5, side - 1 - side / 5] {
                let changes = (1..side)
                    .filter(|&y| covered(x, y - 1) != covered(x, y))
                    .count();
                assert!(changes >= 4, "mip {mip}, column {x}, changes {changes}");
            }
            pixels = downsample(&pixels, side, true);
            side /= 2;
        }
    }
}
