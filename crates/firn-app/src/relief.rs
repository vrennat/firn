//! The small shapes of untouched snow and of rock, worked out once at the start as
//! sheets that repeat without a seam. Each holds its rise per metre across and
//! along the wind, its height, and which of its patches stand out. Averages of
//! averages and a sampler that follows the long thin ground under a pixel keep
//! them sharp near by and let them fade, with no edge, far off.

use crate::render::Gpu;
use wgpu::*;

const N: usize = 512;
/// Drifts, wind carving, hollows, grains and rock, as `DRIFT` to `CRAG` in light.wgsl.
/// They lie behind the layer of random numbers that `field` in light.wgsl reads.
const SHEETS: [fn(f32, f32) -> [f32; 2]; 5] = [drift, carved, hollow, grain, crag];

/// Random bits for a corner of a lattice.
fn bits(x: i32, y: i32, seed: i32) -> u32 {
    let mut h = (x.wrapping_mul(374_761_393))
        .wrapping_add(y.wrapping_mul(668_265_263))
        .wrapping_add(seed.wrapping_mul(1_274_126_177)) as u32;
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h = (h ^ (h >> 16)).wrapping_mul(2_246_822_519);
    h ^ (h >> 15)
}

/// Random number, 0 to 1, for a corner of a lattice.
fn corner(x: i32, y: i32, seed: i32) -> f32 {
    bits(x, y, seed) as f32 / u32::MAX as f32
}

/// Gradient noise about 0, with `nx` by `ny` waves on a sheet of side 1.
fn waves(u: f32, v: f32, nx: i32, ny: i32, seed: i32) -> f32 {
    let (x, y) = (u * nx as f32, v * ny as f32);
    let (i, j) = (x.floor(), y.floor());
    let (fx, fy) = (x - i, y - j);
    let at = |di: i32, dj: i32| {
        let (ci, cj) = (
            (i as i32 + di).rem_euclid(nx),
            (j as i32 + dj).rem_euclid(ny),
        );
        let h = bits(ci, cj, seed);
        let [gx, gy] = [h & 0xffff, h >> 16].map(|b| b as f32 / 32767.5 - 1.);
        gx * (fx - di as f32) + gy * (fy - dj as f32)
    };
    let ease = |t: f32| t * t * t * (t * (t * 6. - 15.) + 10.);
    let (a, b) = (ease(fx), ease(fy));
    let top = at(0, 0) + (at(1, 0) - at(0, 0)) * a;
    let low = at(0, 1) + (at(1, 1) - at(0, 1)) * a;
    1.5 * (top + (low - top) * b)
}

/// Octaves of `waves`, each twice as fine and `gain` times as high. Waves are 0 at
/// the corners of their lattice, so each octave starts somewhere else, or the corners
/// of all of them would meet and show as a grid.
fn rough(u: f32, v: f32, [nx, ny]: [i32; 2], octaves: i32, gain: f32, seed: i32) -> f32 {
    (0..octaves)
        .map(|o| {
            let (u, v) = (u + corner(o, 0, seed), v + corner(o, 1, seed));
            gain.powi(o) * waves(u, v, nx << o, ny << o, seed + o)
        })
        .sum()
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// Pillows as wide as they are long, a little steeper on the side away from
/// the wind.
fn drift(u: f32, v: f32) -> [f32; 2] {
    let body = |v| rough(u, v, [5, 7], 3, 0.42, 11);
    let h = body(v - 0.035 * body(v));
    [h, rough(u, v, [3, 3], 2, 0.5, 71)]
}

/// Hard snow the wind has cut into: flat-topped islands drawn out along it,
/// with a sharp nose against it, and fine scratches over all.
fn carved(u: f32, v: f32) -> [f32; 2] {
    let u = u + 0.012 * rough(u, v, [6, 5], 2, 0.5, 5);
    let body = |v| rough(u, v, [15, 5], 4, 0.55, 23);
    let raw = body(v + 0.05 * body(v));
    let island = smooth(-0.10, 0.22, raw) + 0.55 * smooth(0.28, 0.52, raw);
    let ridge = 1. - (2.4 * waves(u, v, 34, 7, 41)).abs().min(1.);
    let patch = rough(u, v, [4, 3], 2, 0.5, 83);
    let h = island + 0.45 * raw + 0.22 * ridge * ridge * smooth(-0.2, 0.3, patch);
    // Long wisps on the polished sheet. Their edges fade with the
    // same mip levels and shutter footprint as the ridges.
    let wisps = rough(u, v, [31, 3], 3, 0.48, 84);
    [h, 0.4 * patch + 0.83 * wisps]
}

/// What the sun leaves in spring: round hollows that meet in rims.
fn hollow(u: f32, v: f32) -> [f32; 2] {
    let n = 14;
    let u = u + 0.010 * rough(u, v, [9, 9], 2, 0.5, 57);
    let v = v + 0.010 * rough(u, v, [9, 9], 2, 0.5, 58);
    let (x, y) = (u * n as f32, v * n as f32);
    let (i, j) = (x.floor() as i32, y.floor() as i32);
    // A soft least of the squares of the distances, so that the rims are round.
    let mut sum = 0.;
    for dj in -1..=1 {
        for di in -1..=1 {
            let (ci, cj) = ((i + di).rem_euclid(n), (j + dj).rem_euclid(n));
            let cx = (i + di) as f32 + 0.15 + 0.7 * corner(ci, cj, 91);
            let cy = (j + dj) as f32 + 0.15 + 0.7 * corner(ci, cj, 92);
            sum += (-9. * ((x - cx).powi(2) + (y - cy).powi(2))).exp();
        }
    }
    let h = -sum.max(1e-5).ln() / 9.;
    [h.min(0.75), rough(u, v, [4, 4], 2, 0.5, 97)]
}

/// Crumbs and crystals from a hand to a few millimetres wide.
fn grain(u: f32, v: f32) -> [f32; 2] {
    let h = rough(u, v, [11, 11], 5, 0.62, 131);
    let lumps = rough(u, v, [23, 23], 2, 0.5, 151);
    [h + 0.5 * smooth(0.15, 0.55, lumps), lumps]
}

/// A face of rock, across and up: beds that stick out by different amounts and so
/// leave ledges, broken by joints that do not line up, and cut by gullies.
fn crag(u: f32, v: f32) -> [f32; 2] {
    const BEDS: i32 = 13;
    // Joints run across several beds, dying away where the two sides
    // have fractured to about the same depth.
    let wear = rough(u, v, [5, 5], 3, 0.48, 171);
    let x = 7. * u
        + 0.47 * waves(u, v, 3, 2, 191)
        + 0.065 * wear
        + 0.32 * (v * std::f32::consts::TAU).sin();
    let col = x.floor() as i32;
    let across = x - x.floor();
    // Beds dip locally and slip along the same joints that break up the face.
    // Ease the offset through the crack so an exposed lip never tears the tile.
    let shift = |j: i32| corner(j.rem_euclid(7), 0, 190);
    let step = smooth(0.86, 1., across);
    let fault = shift(col) + step * (shift(col + 1) - shift(col));
    let b = (v + 0.033 * wear) * BEDS as f32 + 1.3 * waves(u, v, 3, 2, 194) + 1.65 * fault;
    let (bed, f) = (b.floor() as i32, b - b.floor());
    let slab = |row: i32| {
        let i = row.rem_euclid(BEDS);
        let face = |j: i32| corner(j.rem_euclid(7), i, 183);
        let block = face(col) + (face(col + 1) - face(col)) * step;
        0.12 * corner(i, 11, 184) + 0.88 * block
    };
    let (a, b) = (slab(bed), slab(bed + 1));
    let seam = 1. - smooth(0., 0.062, (across - 0.935).abs());
    let split = 1. - smooth(0., 0.085, (f - 0.89).abs());
    let broken = smooth(-0.16, 0.32, waves(u, v, 6, 4, 196));
    // Only the sections where the step is sharp enough catch a snow lip.
    let shelf = smooth(0.31 + 0.42 * broken, 0.97, f);
    let block = (a + (b - a) * shelf - 0.5) * (0.40 + 0.60 * broken);
    let cavity = seam * (0.06 + 0.34 * broken) + 0.13 * split * (1. - broken);
    let grit = rough(u, v, [10, 29], 3, 0.48, 195);
    let h = block - cavity + 0.25 * grit;
    // The narrow underside stays dark where a bed steps out over the one below.
    let under = (b - a).max(0.) * (1. - smooth(0., 0.12, (f - 0.78).abs()));
    [
        h,
        block + 0.34 * grit - 1.1 * cavity - 0.63 * broken * under,
    ]
}

/// Heights of a sheet to rises per side, height and patches. Rises have a mean
/// square of a quarter and heights and patches of a third, about 0.
fn sheet(shape: fn(f32, f32) -> [f32; 2]) -> Vec<[f32; 4]> {
    let at: Vec<_> = (0..N * N)
        .map(|i| shape((i % N) as f32 / N as f32, (i / N) as f32 / N as f32))
        .collect();
    let mut out: Vec<[f32; 4]> = (0..N * N)
        .map(|i| {
            let (x, y) = (i % N, i / N);
            let h = |x: usize, y: usize| at[y % N * N + x % N][0];
            [
                h(x + 1, y) - h(x + N - 1, y),
                h(x, y + 1) - h(x, y + N - 1),
                at[i][0],
                at[i][1],
            ]
        })
        .collect();
    let mean =
        |k: usize, f: fn(f32) -> f32| out.iter().map(|t| f(t[k])).sum::<f32>() / (N * N) as f32;
    let middle = std::array::from_fn::<_, 4, _>(|k| mean(k, |v| v));
    let square = std::array::from_fn::<_, 4, _>(|k| mean(k, |v| v * v) - middle[k].powi(2));
    let rise = 0.25 / (0.5 * (square[0] + square[1])).sqrt();
    let scale = [rise, rise, 0.33 / square[2].sqrt(), 0.33 / square[3].sqrt()];
    for t in &mut out {
        *t = std::array::from_fn(|k| (t[k] - middle[k]) * scale[k]);
    }
    out
}

fn halved(from: &[[f32; 4]], side: usize) -> Vec<[f32; 4]> {
    let half = side / 2;
    (0..half * half)
        .map(|i| {
            let j = i / half * 2 * side + i % half * 2;
            std::array::from_fn(|k| {
                0.25 * (from[j][k] + from[j + 1][k] + from[j + side][k] + from[j + side + 1][k])
            })
        })
        .collect()
}

// The random layer is read at level zero only. In its unused next level
// store pebble normals, brightness and the lines focused by the waves.
// The two nearest distances and light falloff are adapted from dxu,
// wobble-fx pond.mjs (MIT, see packaging/licenses/wobble-fx.txt).
fn gravel() -> Vec<[u8; 4]> {
    const SIDE: usize = N / 2;
    const COUNT: i32 = 14;
    let mut centres = Vec::with_capacity((COUNT * COUNT) as usize);
    for j in 0..COUNT {
        for i in 0..COUNT {
            let seed = |k| corner(i, j, k);
            centres.push((
                0.12 + 0.76 * seed(233),
                0.12 + 0.76 * seed(234),
                0.056 + 0.603 * seed(235).powi(2),
                seed(236),
            ));
        }
    }
    let stone = |pixel: usize| {
        let axis = |i: usize| (i as f32 + 0.5) * COUNT as f32 / SIDE as f32;
        let (x, y) = (axis(pixel % SIDE), axis(pixel / SIDE));
        let (mut a, mut b) = (8_f32, 8_f32);
        let mut nearest = (0., 0., 0., 0.);
        for j in y as i32 - 1..=y as i32 + 1 {
            for i in x as i32 - 1..=x as i32 + 1 {
                let k = j.rem_euclid(COUNT) * COUNT + i.rem_euclid(COUNT);
                let (u, v, radius, shade) = centres[k as usize];
                let (dx, dy) = (x - (i as f32 + u), y - (j as f32 + v));
                let d = dx * dx + dy * dy;
                b = b.min(a.max(d));
                if d < a {
                    a = d;
                    nearest = (dx, dy, radius, shade);
                }
            }
        }
        let (dx, dy, radius, shade) = nearest;
        let gap = b.sqrt() - a.sqrt();
        let u = x / COUNT as f32;
        let v = y / COUNT as f32;
        let sand = waves(u, v, 3, 4, 149);
        let rubble = waves(u, v, 11, 8, 150);
        let grit = corner((pixel % SIDE) as i32, (pixel / SIDE) as i32, 151);
        // Fine gravel in patches, with a few shoulders rising out of the sand.
        let cover = smooth(-0.34, 0.29, rubble - sand);
        let grain = (grit - 0.5) * (0.044 + 0.12 * cover);
        let bed = 0.26 + 0.045 * sand + 0.035 * rubble + grain;
        let rim = (0.74 * gap).min(radius - a.sqrt()) - 0.10 * sand + 0.028 * rubble;
        let edge = smooth(-0.04, 0.05, rim) * smooth(-0.21, 0.10, cover - sand);
        let shoulder = smooth(0., 0.16, rim);
        let grey = 0.16 + 0.125 * shade + 0.14 * shade.powi(12);
        let value = grey * (0.75 + 0.29 * shoulder) + 0.12 * grain;
        let focused = (-24. * gap).exp() + 0.36 * (-6. * gap).exp();
        let normal = edge * (1. - 0.77 * shoulder);
        [
            0.5 + dx * normal,
            0.5 + dy * normal,
            bed + edge * (value - bed),
            focused / 1.36,
        ]
        .map(|v| (v * 255.).round() as u8)
    };
    (0..SIDE * SIDE).map(stone).collect()
}

pub fn bake(g: &Gpu) -> (TextureView, Sampler) {
    let texture = g.device.create_texture(&TextureDescriptor {
        label: Some("snow relief"),
        size: Extent3d {
            width: N as u32,
            height: N as u32,
            depth_or_array_layers: 1 + SHEETS.len() as u32,
        },
        dimension: TextureDimension::D2,
        format: TextureFormat::Rgba8Unorm,
        mip_level_count: N.ilog2() + 1,
        sample_count: 1,
        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let write = |layer: u32, mip: u32, texels: &[[u8; 4]]| {
        let side = N as u32 >> mip;
        g.queue.write_texture(
            TexelCopyTextureInfo {
                texture: &texture,
                mip_level: mip,
                origin: Origin3d {
                    x: 0,
                    y: 0,
                    z: layer,
                },
                aspect: TextureAspect::All,
            },
            bytemuck::cast_slice(texels),
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * side),
                rows_per_image: None,
            },
            Extent3d {
                width: side,
                height: side,
                depth_or_array_layers: 1,
            },
        );
    };
    // Four independent value fields per filtered tap. The shader combines them
    // in metres at unrelated scales and orientations. Only read at full size.
    let mut rng = firn_sim::math::Pcg32::new(813, 291);
    let random: Vec<_> = (0..N * N).map(|_| rng.next_u32().to_le_bytes()).collect();
    write(0, 0, &random);
    write(0, 1, &gravel());
    for (layer, shape) in (1..).zip(SHEETS) {
        let mut level = sheet(shape);
        for mip in 0..=N.ilog2() {
            let texels: Vec<_> = level
                .iter()
                .map(|t| t.map(|v| (128. + v.clamp(-1., 1.) * 127.).round() as u8))
                .collect();
            write(layer, mip, &texels);
            level = halved(&level, N >> mip);
        }
    }
    let sampler = g.device.create_sampler(&SamplerDescriptor {
        label: Some("snow relief"),
        address_mode_u: AddressMode::Repeat,
        address_mode_v: AddressMode::Repeat,
        mag_filter: FilterMode::Linear,
        min_filter: FilterMode::Linear,
        mipmap_filter: MipmapFilterMode::Linear,
        anisotropy_clamp: 4,
        ..Default::default()
    });
    (texture.create_view(&Default::default()), sampler)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rock_beds_break_across_the_face() {
        // A bed can persist through several joints, but its height and colour
        // should vary across the cliff. A single tone shared across a whole row
        // draws a stripe at every scale of the rock texture.
        let mut sum = 0.;
        let mut mean_square = 0.;
        let mut rows = 0.;
        const SIDE: usize = 128;
        let n = SIDE as f32;
        for y in 0..SIDE {
            let mut row = 0.;
            for x in 0..SIDE {
                let tone = crag(x as f32 / n, y as f32 / n)[1];
                row += tone;
                mean_square += tone * tone;
            }
            sum += row;
            rows += (row / n).powi(2);
        }
        let offset = (sum / (n * n)).powi(2);
        let shared = (rows / n - offset) / (mean_square / (n * n) - offset);
        assert!(
            shared < 0.15,
            "fraction of tone variance in horizontal bands: {shared:.3}"
        );
    }

    #[test]
    fn sheets_repeat_without_a_seam_and_lean_no_way() {
        for (k, shape) in SHEETS.into_iter().enumerate() {
            let level = sheet(shape);
            let rise = |i: usize| level[i][0].hypot(level[i][1]);
            let edge = (0..N).map(|x| rise(x) + rise(x * N)).sum::<f32>() / (2 * N) as f32;
            let all = (0..N * N).map(rise).sum::<f32>() / (N * N) as f32;
            assert!(
                (0.6..1.6).contains(&(edge / all)),
                "sheet {k}: {edge} {all}"
            );
            for c in 0..4 {
                let mean = level.iter().map(|t| t[c]).sum::<f32>() / (N * N) as f32;
                assert!(mean.abs() < 1e-3, "sheet {k} leans {mean} in {c}");
            }
        }
    }
}
