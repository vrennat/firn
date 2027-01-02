//! Fixed, world-space terrain outside the moving clipmap. The dense centre
//! overlaps its outer ring. Spacing grows gradually toward the horizon.
use crate::{groundwork::each, light::Light, post::HDR, render::*, ride::Hill};
use firn_sim::terrain::{SurfacePoint, Terrain};
use glam::{DVec3, Mat4, Vec2, Vec3};
use wgpu::{util::DeviceExt, *};

fn ease(x: f32) -> f32 {
    let t = x.clamp(0., 1.);
    t * t * (3. - 2. * t)
}
fn noise(p: Vec2) -> f32 {
    let cell = p.floor().as_ivec2();
    let sample = |x: i32, z: i32| {
        let mut k = ((cell.x + x) as u32).wrapping_mul(0x9e3779b9)
            ^ ((cell.y + z) as u32).wrapping_mul(0x86d516e5);
        k = (k ^ (k >> 16)).wrapping_mul(0x7feb352d);
        k = (k ^ (k >> 15)).wrapping_mul(0x846ca68b);
        (k ^ (k >> 16)) as f32 * (2. / u32::MAX as f32) - 1.
    };
    let f = p - p.floor();
    let row = |j| sample(0, j) * (1. - ease(f.x)) + sample(1, j) * ease(f.x);
    row(0) * (1. - ease(f.y)) + row(1) * ease(f.y)
}

// Let the crest continue off both shoulders. Warp the boundary coordinate
// as it recedes to avoid stretching one row of the tile into a plateau.
// The heights below fit a valley at `firn_world::VALLEY`. `lift` moves them.
pub(crate) fn apron(h: &dyn Terrain, x: f64, z: f64) -> f64 {
    let size = h.bounds().max_x as f32;
    let lift = lift(h);
    let p = Vec2::new(x as f32, z as f32);
    let outside = p - p.clamp(Vec2::ZERO, Vec2::splat(size));
    let d = outside.length();
    let q = p + Vec2::new(outside.y, outside.x) * noise(p / 740.) * 0.52;
    let at = |p: Vec2| (h.height(p.x as f64, p.y as f64) - lift) as f32;
    let mut y = at(q);
    // Attenuate small boundary features away from the tile. Otherwise
    // a boulder-sized bump extrudes into an entire ridge on the apron.
    if d > 0. {
        let delta = Vec2::new(outside.y, outside.x).normalize() * d.min(320.) * 0.085;
        let mean = (at(q - delta) + at(q + delta) + at(q - 2. * delta) + at(q + 2. * delta)) * 0.25;
        y += (mean - y) * ease(d / 180.) * 0.8;
    }
    let relief =
        noise(p / 543.) * 140. + noise(p / 211.) * 51. + noise(p / 83.) * 14. + noise(p / 31.) * 5.;
    let a = ease(d / 2200.);
    let foothills = ease(d / 530.) * (20. + noise(p / 270.) * 87. + noise(p / 109.) * 22.);

    // Rib the foothills with branching spurs. Keep one broad, flat
    // glacial trough below the southern boundary for the frozen lake.
    let warp = noise(p / 310.) * 85. + noise(p / 90.) * 19.;
    let ribs = (1. - noise((p + warp) / 196.).abs()).powi(3) * 107.
        + (1. - noise((p + warp * 0.33) / 91.).abs()).powi(2) * 34.;
    let land = y * (1. - a)
        + (1520. + relief) * a
        + foothills
        + ease(d / 610.) * (relief * 0.73 + (y - 1640.).clamp(0., 800.) * 0.14)
        + ease(d / 620.) * ribs;
    // Let the spurs descend beyond the last fringe trees.
    let land = land + (1598. - land) * 0.56 * ease((d - 1100.) / 1100.);
    lake_floor(p, size, land) as f64 + lift
}

fn lake_floor(p: Vec2, size: f32, land: f32) -> f32 {
    let distance = if p.y >= size {
        p.y - size
    } else if p.y < 0. && size == 5376. {
        -p.y
    } else {
        return land;
    };
    let bank = shore(p, size);
    let amount = ease(distance / 128.) * ease((520. - bank) / 460.);
    let bed = 1598. + bank.max(0.) * 0.12;
    village_bank(p, size, land + (bed - land) * amount)
}

/// Carry the existing fringe forest over two low shoulders between
/// Alderhorn's village and the lake. Both are outside the skiable square.
fn village_bank(p: Vec2, size: f32, floor: f32) -> f32 {
    let south = p.y - size;
    let run = (south - 12.).min(320. - south);
    if size != 5376. || run <= 0. {
        return floor;
    }
    // Broad crests keep the tree roots under even the 25.6 m clip mesh.
    let west = 1667. - ((p.x - 2240.) / 44.).powi(2) - ((south - 82.) / 14.).powi(2);
    let east = 1666. - ((p.x - 2640.) / 33.).powi(2) - ((south - 115.) / 19.).powi(2);
    // Taper at either edge even on a low floor. Allow the full crest
    // a half mesh cell before its peak so the taper cannot cut into it.
    let rise = (west.max(east) - floor).clamp(0., run * 1.25);
    floor + rise * rise / (rise + 3.)
}

/// How much higher the valley lies than `firn_world::VALLEY`, m.
fn lift(h: &dyn Terrain) -> f64 {
    h.valley().map_or(0., |y| y - firn_world::VALLEY)
}

/// Signed distance across the glacial troughs. Keep the shelves and
/// fringe trees on the same banks as the water in `rangeAir`.
fn shore(p: Vec2, size: f32) -> f32 {
    if p.y < 0. && size == 5376. {
        // Taper both ends below White Arrow, before the outer divide rises.
        let x = p.x - 3330.;
        let channel = p.y + 865. - 62. * (x * 0.0042).sin() - 25. * (x * 0.0097).sin();
        return channel.abs() + x * x / 3130. - 424.;
    }
    let x = p.x - (size * 0.5 - 120.);
    let river = p.y - (size + 610.) - 148. * (x * 0.003).sin() - 54. * (x * 0.0067).sin();
    let radius = 33. + 230. * ease(1. - (x / 1720.).abs());
    river.abs() - radius
}
pub fn surface(h: &dyn Terrain, x: f64, z: f64) -> SurfacePoint {
    if h.valley().is_none() || h.bounds().contains(x, z) {
        return h.surface(x, z);
    }
    let y = apron(h, x, z);
    SurfacePoint {
        height: y,
        dhdx: (apron(h, x + 1., z) - y),
        dhdz: (apron(h, x, z + 1.) - y),
    }
}

// Beyond the last ridge, the back slope must hide the end of
// the mesh even when looking out from the top of the ski area.
const BACK_SLOPE: f32 = 11_500.;
const EXTENT: f32 = 14_700.;

// A steep headwall facing the valley, a gentler dip slope away from it
// and two shoulders of unequal length. Where one wall overtakes another
// the divide turns a corner, leaving an arête running down from it.
struct Peak {
    top: Vec2,
    outward: Vec2,
    rise: f32,
    pitch: f32,
    crest: f32,
}

impl Peak {
    fn height(&self, p: Vec2) -> f32 {
        let delta = p - self.top;
        let across = self.outward.perp_dot(delta);
        let away = self.outward.dot(delta);
        let wall = (-1.24 * away).max(0.62 * away) + 0.32 * across.abs();
        let shoulder = self.pitch * (across.abs() - self.crest).max(0.) + 0.47 * away.abs();
        self.rise - wall.max(shoulder) - 0.14 * across
    }
}

const PEAKS: usize = 17;

struct Divide {
    offset: Vec2,
    peaks: [Peak; PEAKS],
}

impl Divide {
    fn new(seed: u64) -> Self {
        let phase = (seed % 4096) as f32;
        let mut rng = firn_sim::math::Pcg32::new(seed, 87);
        let peaks = std::array::from_fn(|i| {
            let angle =
                (i as f32 + rng.range(-0.74, 0.74) as f32) * std::f32::consts::TAU / PEAKS as f32;
            // Nearby shoulders sit in front of larger, more distant summits.
            let radius = rng.range(5650., 10300.) as f32;
            let lean = rng.range(-0.85, 0.85) as f32;
            let rise = (520. + 0.072 * radius) * rng.range(0.67, 1.54) as f32;
            let shape = rng.unit() as f32;
            Peak {
                top: Vec2::from_angle(angle) * radius,
                outward: Vec2::from_angle(angle + lean),
                rise: rise + 340. * shape.powi(3),
                pitch: 0.39 + 0.39 * shape,
                crest: 510. * (1. - shape).powi(2),
            }
        });
        Self {
            offset: Vec2::new((phase * 1.71).cos(), (phase * 0.79).sin()) * 29.,
            peaks,
        }
    }

    fn height(&self, p: Vec2) -> f32 {
        let back = (p.abs().max_element() - BACK_SLOPE).max(0.);
        let landscape = |at: Vec2| noise(at + self.offset);
        // Fold the whole chain together so that a crease in the crest
        // continues through the spurs and the cirques between them.
        let fold = |q: Vec2| Vec2::new(landscape(q), landscape(q + 73.));
        let q = p + fold(p / 2100.) * 620. + fold(p / 670. + 31.) * 176.;
        // Continue the lake valley through a broad glacial pass in the
        // southern divide. The distant walls stay high on either side.
        let pass = ease((q.y - 3000.) / 2400.) * ease((6900. - q.x.abs()) / 6200.);
        let peak = self
            .peaks
            .iter()
            .map(|top| top.height(q))
            .fold(0., f32::max)
            * (1. - ease(back / 2200.))
            * (1. - 0.52 * pass);
        let d = q.length();
        let mass = 370. * (1. - ((d - 6400.) / 3000.).abs()).max(0.);
        // Project the folded slopes partway onto a circle around the
        // valley. This stretches the ribs downhill, splitting a single
        // smooth flank into buttresses with hanging basins between.
        let flank = q * (0.28 + 5100. / d.max(1000.));
        let rib = 1. - landscape(flank / 620. + 81.).abs();
        let peak = peak + ease(peak / 660.) * (rib * rib - 0.42) * 465.;
        let ridge_at = |at| (1. - landscape(at).abs()).powi(2) - 0.41;
        let ridge =
            ridge_at(q / 2300.) + 0.46 * ridge_at(Vec2::new(0.83, -0.55).rotate(q) / 1090. + 13.);
        1530.
            + mass * (0.64 + landscape(q / 2550. + 13.) * 0.36)
            + peak
            + ridge * (265. + mass * 0.32 + peak * 0.14)
            - 0.00024 * back * back
    }
}

// Steepest descent gives a drainage forest. Accumulate area upstream to
// downstream, then solve implicit stream power with the new bed downstream.
fn erode(h: &mut [f32], axis: &[f32], start: f32) {
    let n = axis.len();
    // Nothing inside the apron can be cut. Keep those dense samples
    // out of the sort and let the streams end where they reach it.
    let mut order: Vec<_> = (1..n - 1)
        .flat_map(|z| (1..n - 1).map(move |x| z * n + x))
        .filter(|i| Vec2::new(axis[i % n], axis[i / n]).length_squared() > start * start)
        .collect();
    order.sort_unstable_by(|&a, &b| h[a].total_cmp(&h[b]));
    let mut area = vec![0f32; h.len()];
    let mut next = vec![None; h.len()];
    for &i in order.iter().rev() {
        let (x, z) = (i % n, i / n);
        let mut best = 0.;
        for r in z - 1..=z + 1 {
            for c in x - 1..=x + 1 {
                let j = r * n + c;
                if h[j] >= h[i] {
                    continue;
                }
                let l = Vec2::new(axis[c] - axis[x], axis[r] - axis[z]).length();
                let slope = (h[i] - h[j]) / l;
                if slope > best {
                    best = slope;
                    next[i] = Some((j, l));
                }
            }
        }
        if let Some((j, _)) = next[i] {
            // Centre each catchment on its vertex, even where the grid
            // coarsens. Rain here reaches the channel below in full, but
            // only a trickle cuts the bare crest where it first lands.
            let cell = 0.25 * (axis[x + 1] - axis[x - 1]) * (axis[z + 1] - axis[z - 1]);
            area[j] += area[i] + cell;
            area[i] += 0.13 * cell;
        }
    }
    for i in order {
        if let Some((j, l)) = next[i] {
            let r = Vec2::new(axis[i % n], axis[i / n]).length();
            let k = 0.33 * area[i].sqrt() / l * ease((r - start) / 1600.);
            h[i] = (h[i] + k * h[j]) / (1. + k);
        }
    }
}
// Toward the horizon a grid cell can be ten times deeper than it
// is wide. Filter the eroded height field over both axes
// before deriving both the normals and the long-range shadows. Vary
// the radius continuously to avoid steps where a new tap enters.
fn filter_relief(h: &mut [f32], axis: &[f32], start: f32) {
    let n = axis.len();
    for stride in [1, n] {
        let input = h.to_vec();
        for j in 1..n - 1 {
            for i in 1..n - 1 {
                let width = (axis[i + 1] - axis[i - 1]).max(axis[j + 1] - axis[j - 1]);
                let radius =
                    width * 0.72 * ease((axis[i].abs().max(axis[j].abs()) - start) / 1650.);
                let centre = if stride == 1 { i } else { j };
                let k = j * n + i;
                let mut sum = input[k];
                let mut total = 1.;
                for t in 1..=centre.min(n - 1 - centre) {
                    let d = (axis[centre + t] - axis[centre - t]) * 0.5;
                    if d >= radius {
                        break;
                    }
                    let weight = 1. - ease(d / radius);
                    sum += weight * (input[k - t * stride] + input[k + t * stride]);
                    total += 2. * weight;
                }
                h[k] = sum / total;
            }
        }
    }
}

/// A square of the grid that is drawn or left out as a whole.
#[derive(Clone)]
struct Tile {
    indices: std::ops::Range<u32>,
    middle: Vec3,
    radius: f32,
}

/// Cells on each side of a tile.
const TILE: usize = 24;

/// Cuts a grid of `n` by `n` vertices into tiles.
fn tiles(vertices: &[[f32; 6]], n: usize, contours: bool) -> (Vec<u32>, Vec<Tile>) {
    let mut indices = Vec::with_capacity(6 * n * n);
    let mut tiles = vec![];
    let starts = || (0..n - 1).step_by(TILE);
    for (z, x) in starts().flat_map(|z| starts().map(move |x| (z, x))) {
        let start = indices.len() as u32;
        let (mut low, mut high) = (Vec3::MAX, Vec3::MIN);
        for j in z..(z + TILE).min(n - 1) {
            for i in x..(x + TILE).min(n - 1) {
                let a = (j * n + i) as u32;
                let b = a + n as u32;
                // Both diagonals span the same distance in plan. Join the
                // closer heights so a snowy lip follows the contour instead
                // of projecting one triangle down the wall in every cell.
                let height = |k: u32| vertices[k as usize][1];
                let corners = if contours
                    && (height(a) - height(b + 1)).abs() < (height(b) - height(a + 1)).abs()
                {
                    [a, b, b + 1, a, b + 1, a + 1]
                } else {
                    [a, b, a + 1, a + 1, b, b + 1]
                };
                for k in corners {
                    let p = Vec3::from_slice(&vertices[k as usize]);
                    (low, high) = (low.min(p), high.max(p));
                    indices.push(k);
                }
            }
        }
        tiles.push(Tile {
            indices: start..indices.len() as u32,
            middle: (low + high) * 0.5,
            // `rangeVertex` lowers it by up to 180 m near the eye.
            radius: low.distance(high) * 0.5 + 180.,
        });
    }
    (indices, tiles)
}

// Change in grade across one vertex. Positive in a gully that catches
// snow, negative on a spur. A planar slope stays neutral on this
// nonuniform grid, even where cells begin to stretch toward the horizon.
fn shelter(h: &[f32], axis: &[f32], x: usize, z: usize, start: f32) -> f32 {
    let n = axis.len();
    let i = z * n + x;
    let r = Vec2::new(axis[x], axis[z]).length();
    if r <= start || x == 0 || z == 0 || x + 1 == n || z + 1 == n {
        return 0.;
    }
    let bend = |k: usize, stride: usize| {
        (h[i + stride] - h[i]) / (axis[k + 1] - axis[k])
            - (h[i] - h[i - stride]) / (axis[k] - axis[k - 1])
    };
    (bend(x, 1) + bend(z, n)).clamp(-1., 1.) * ease((r - start) / 1600.)
}

/// Keep two full cells past the square for interpolation and the normals.
/// Limit the dense half to about 112 cells (24 m spacing at 5376 m,
/// still finer than the last 25.6 m clip ring).
struct Grid {
    step: f32,
    dense: f32,
    filter: f32,
    blend: f32,
    erosion: f32,
}

impl Grid {
    fn new(half: f32) -> Self {
        let step = (half / 112.).max(21.);
        let dense = (half + 2. * step).max(2300.);
        // Spacing and filtering follow the sides. The divide and its
        // drainage follow the corners and keep the same apron beyond them.
        let blend = 3500. + (dense - 2300.) * std::f32::consts::SQRT_2;
        Self {
            step,
            dense,
            filter: dense + 250.,
            blend,
            erosion: blend + 200.,
        }
    }

    fn backdrop(&self, p: Vec2) -> f32 {
        ease((p.length() - self.blend) / 1700.)
    }

    fn axis(&self) -> Vec<f32> {
        let mut half = vec![0f32];
        let mut step = self.step;
        while *half.last().unwrap() < EXTENT {
            let v = half.last().unwrap() + step;
            half.push(v);
            if v > self.dense {
                // Keep the skyline resolved. The back slope needs fewer triangles.
                step = if v < 9800. {
                    (step * 1.020).min(162.)
                } else {
                    (step * 1.053).min(340.)
                };
            }
        }
        half.iter()
            .skip(1)
            .rev()
            .map(|x| -x)
            .chain(half.iter().copied())
            .collect()
    }
}

/// The position and slope of each vertex, and where the rows and columns are.
fn grid(hill: &Hill) -> (Vec<[f32; 6]>, Vec<f32>) {
    let real = matches!(hill, Hill::Mountain(_));
    let lift = lift(&**hill) as f32;
    let center = if real {
        Vec2::splat(hill.bounds().max_x as f32 * 0.5)
    } else {
        Vec2::new(140., 280.)
    };
    let layout = Grid::new(center.x);
    let axis = layout.axis();
    let n = axis.len();
    let divide = hill
        .world()
        .map_or_else(|| Divide::new(0), |w| Divide::new(w.mountain().seed));
    let row = |j: usize| -> Vec<f32> {
        let height = |&x: &f32| {
            let p = Vec2::new(x, axis[j]);
            let q = p + center;
            let t = layout.backdrop(p);
            let y = if t >= 1. {
                0.
            } else if real {
                apron(&**hill, q.x as f64, q.y as f64) as f32
            } else {
                hill.height(q.x as f64, q.y as f64) as f32 + 1870.
            };
            let background = if t > 0. { divide.height(p) + lift } else { 0. };
            y * (1. - t) + t * background - if real { 0. } else { 1870. }
        };
        axis.iter().map(height).collect()
    };
    let mut h = each(0..n, row).concat();
    erode(&mut h, &axis, layout.erosion);
    filter_relief(&mut h, &axis, layout.filter);
    let vertex = |i: usize| {
        let (x, z) = (i % n, i / n);
        let (l, r) = (x.saturating_sub(1), (x + 1).min(n - 1));
        let (a, b) = (z.saturating_sub(1), (z + 1).min(n - 1));
        let dx = (h[z * n + r] - h[z * n + l]) / (axis[r] - axis[l]);
        let dz = (h[b * n + x] - h[a * n + x]) / (axis[b] - axis[a]);
        let q = Vec2::new(axis[x], axis[z]) + center;
        // The unnormalized normal is (-dx, 1, -dz). Store shelter
        // in place of the constant so the mesh layout stays the same.
        [
            q.x,
            h[i],
            q.y,
            -dx,
            shelter(&h, &axis, x, z, layout.erosion),
            -dz,
        ]
    };
    let row = |j: usize| (j * n..(j + 1) * n).map(vertex).collect::<Vec<_>>();
    (each(0..n, row).concat(), axis)
}

/// The map of a mountain has a texel every so many metres.
const STEP: f64 = 8.;

// Piste posts are 4 m apart. A single sample at each 8 m lighting post
// skips alternate bends. Filter both axes before reducing the resolution.
fn piste_coverage(inside: impl Fn(f64, f64) -> bool) -> u8 {
    fn along(at: impl Fn(f64) -> u16) -> u16 {
        at(-STEP) + 4 * at(-STEP * 0.5) + 6 * at(0.) + 4 * at(STEP * 0.5) + at(STEP)
    }
    let weight = along(|z| along(|x| u16::from(inside(x, z))));
    ((weight * 255 + 128) / 256) as u8
}

/// A map of the whole mountain: how much of the sun is hidden, which is left open here,
/// trees, pistes, and how much sky there is. Then the height of every texel, m.
fn baked(w: &firn_world::World) -> ((u32, Vec<[u8; 4]>), Vec<f32>) {
    let size = w.size();
    let n = (size / STEP) as u32 + 1;
    let row = |j: usize| -> Vec<f32> {
        let height = |i| w.height(f64::from(i) * STEP, j as f64 * STEP) as f32;
        (0..n).map(height).collect()
    };
    let heights = each(0..n as usize, row).concat();
    let ni = n as i32;
    let dirs: [(i32, i32, f32); 8] = [
        (1, 0, STEP as f32),
        (-1, 0, STEP as f32),
        (0, 1, STEP as f32),
        (0, -1, STEP as f32),
        (1, 1, (STEP * std::f64::consts::SQRT_2) as f32),
        (-1, -1, (STEP * std::f64::consts::SQRT_2) as f32),
        (1, -1, (STEP * std::f64::consts::SQRT_2) as f32),
        (-1, 1, (STEP * std::f64::consts::SQRT_2) as f32),
    ];
    let texel = |i: u32| {
        let ix = (i % n) as i32;
        let iz = (i / n) as i32;
        let x = f64::from(i % n) * STEP;
        let z = f64::from(i / n) * STEP;
        let h0 = heights[i as usize];
        let mut sky_sum = 0.0f32;
        for (dx, dz, unit) in dirs {
            let mut max_slope = 0.0f32;
            for step in [1, 2, 4, 8, 16, 32, 64] {
                let sx = ix + dx * step;
                let sz = iz + dz * step;
                if sx < 0 || sz < 0 || sx >= ni || sz >= ni {
                    break;
                }
                let dh = heights[(sz * ni + sx) as usize] - h0;
                max_slope = max_slope.max(dh / (unit * step as f32));
            }
            let sin_h = max_slope / (1.0 + max_slope * max_slope).sqrt();
            sky_sum += 1.0 - sin_h;
        }
        let svf = ((sky_sum * 0.125).clamp(0.0, 1.0) * 255.0).round() as u8;
        [
            0,
            (w.land(x, z).tree_density * 255.) as u8,
            piste_coverage(|dx, dz| w.piste(x + dx, z + dz)),
            svf,
        ]
    };
    let row = |j: usize| {
        let from = j as u32 * n;
        (from..from + n).map(texel).collect::<Vec<_>>()
    };
    ((n, each(0..n as usize, row).concat()), heights)
}

/// How much of the sun the land hides from every texel of row `j` of a square map of
/// `heights`, `n` along each side. Follows the ray towards the sun and looks at every row
/// or column of texels that it crosses: longer steps would miss a ridge from one texel and
/// meet it from the next, and leave teeth along the edge of its shadow.
fn hidden(heights: &[f32], n: usize, top: f32, sun: Vec3, j: usize) -> Vec<u8> {
    // Half the width of the edge, rad. The sun itself is 0.0047 to either side.
    const EDGE: f32 = 0.009;
    let key = Vec2::new(sun.x, sun.z);
    let key = key / key.abs().max_element().max(1e-6);
    let step = key.length() * STEP as f32;
    let elevation = sun.y.asin();
    let (low, high) = ((elevation - EDGE).tan(), (elevation + EDGE).tan());
    let end = (n - 1) as f32;
    let texel = |i: usize| {
        let own = heights[j * n + i];
        let mut rise = f32::NEG_INFINITY;
        let mut k = 1.;
        // Straight up nothing is in the way.
        while key != Vec2::ZERO && rise < high {
            let q = Vec2::new(i as f32, j as f32) + key * k;
            let d = k * step;
            if q.min_element() < 0. || q.max_element() > end || own + low * d > top {
                break;
            }
            let at = q.floor().min(Vec2::splat(end - 1.));
            let t = q - at;
            let a = at.y as usize * n + at.x as usize;
            let row = |a: usize| heights[a] * (1. - t.x) + heights[a + 1] * t.x;
            rise = rise.max((row(a) * (1. - t.y) + row(a + n) * t.y - own) / d);
            k += 1.;
        }
        let dark = ((rise.atan() - elevation) / (2. * EDGE) + 0.5).clamp(0., 1.);
        (255. * dark * dark * (3. - 2. * dark)).round() as u8
    };
    (0..n).map(texel).collect()
}

// A shadow sample stands for ground on both sides of the post. Integrate
// the linear ramps between neighbours along each axis, with the edges
// extended. This leaves the angular penumbra of distant blockers intact.
fn shade_map(map: &mut [[u8; 4]], shade: &mut [Vec<u8>]) {
    let n = shade.len();
    if n == 0 {
        return;
    }
    let tent = |lo: u8, mid: u8, hi: u8| {
        ((u16::from(lo) + 2 * u16::from(mid) + u16::from(hi) + 2) >> 2) as u8
    };
    for row in shade.iter_mut() {
        let mut left = row[0];
        for x in 0..n {
            let centre = row[x];
            row[x] = tent(left, centre, row[(x + 1).min(n - 1)]);
            left = centre;
        }
    }
    for (z, row) in map.chunks_exact_mut(n).enumerate() {
        let prev = &shade[z.saturating_sub(1)];
        let next = &shade[(z + 1).min(n - 1)];
        for (x, texel) in row.iter_mut().enumerate() {
            texel[0] = tent(prev[x], shade[z][x], next[x]);
        }
    }
}

/// Where trees stop on a mountain, in steps of 10 m from 500 m below the tree
/// line of the first one, for the forest painted on far ground.
fn tree_line(mountain: &firn_world::Mountain) -> u8 {
    const FIRST: f64 = 2240.;
    let above = mountain.tree_line() - mountain.lift() - FIRST;
    ((above + 500.) / 10.).round().clamp(0., 250.) as u8
}

/// The far ground of a hill, ready for the chip once it is lit.
pub struct Far {
    vertices: Vec<[f32; 6]>,
    /// How steeply the ground rises towards the sun from each of them.
    horizon: Vec<f32>,
    indices: Vec<u32>,
    tiles: Vec<Tile>,
    /// Where the rows and columns of `vertices` are, m from its middle.
    axis: Vec<f32>,
    /// The heights under `map` and the highest of them, m.
    heights: Vec<f32>,
    top: f32,
    /// Shade and forest for all of a mountain, see [`baked`].
    map: Option<(u32, Vec<[u8; 4]>)>,
}

impl Far {
    pub fn new(hill: &Hill) -> Self {
        let (vertices, axis) = grid(hill);
        let (indices, tiles) = tiles(&vertices, axis.len(), hill.world().is_some());
        let (map, heights) = hill.world().map(baked).unzip();
        let heights = heights.unwrap_or_default();
        Self {
            top: heights.iter().copied().fold(f32::NEG_INFINITY, f32::max),
            heights,
            horizon: vec![0.; vertices.len()],
            vertices,
            indices,
            tiles,
            axis,
            map,
        }
    }

    pub fn rows(&self) -> usize {
        self.axis.len()
    }

    /// `horizon` for a row of vertices.
    pub fn horizon(&self, sun: Vec3, j: usize) -> Vec<f32> {
        let (axis, n) = (&self.axis, self.axis.len());
        let key = Vec2::new(sun.x, sun.z).normalize_or_zero();
        let h = |i: usize| self.vertices[i][1];
        let (a, b) = (j.saturating_sub(1), (j + 1).min(n - 1));
        let vertex = |x: usize| {
            let (l, r) = (x.saturating_sub(1), (x + 1).min(n - 1));
            let (p, own) = (Vec2::new(axis[x], axis[j]), h(j * n + x));
            let mut horizon = 0f32;
            let mut d = ((axis[r] - axis[l]).max(axis[b] - axis[a])) * 0.8;
            while d < 4200. {
                let q = p + key * d;
                let [i, k] = [q.x, q.y].map(|q| axis.partition_point(|v| *v < q).clamp(1, n - 1));
                let u = ((q.x - axis[i - 1]) / (axis[i] - axis[i - 1])).clamp(0., 1.);
                let v = ((q.y - axis[k - 1]) / (axis[k] - axis[k - 1])).clamp(0., 1.);
                let row = |z: usize| h(z * n + i - 1) * (1. - u) + h(z * n + i) * u;
                horizon = horizon.max((row(k - 1) * (1. - v) + row(k) * v - own) / d);
                d *= 1.55;
            }
            horizon
        };
        (0..n).map(vertex).collect()
    }

    pub fn map_rows(&self) -> usize {
        self.map.as_ref().map_or(0, |(n, _)| *n as usize)
    }

    /// How much of the sun is hidden, for a row of the map.
    pub fn shade(&self, sun: Vec3, j: usize) -> Vec<u8> {
        hidden(&self.heights, self.map_rows(), self.top, sun, j)
    }

    #[cfg(test)]
    pub fn bytes(&self) -> impl Iterator<Item = &u8> {
        let map = self.map.iter().flat_map(|(_, map)| map.as_flattened());
        bytemuck::cast_slice(&self.horizon).iter().chain(map)
    }

    /// Takes over all rows of both.
    pub fn light(&mut self, horizon: Vec<Vec<f32>>, mut shade: Vec<Vec<u8>>) {
        self.horizon = horizon.concat();
        if let Some((_, map)) = &mut self.map {
            shade_map(map, &mut shade);
        }
    }
}

pub struct Range {
    pipe: RenderPipeline,
    depth: RenderPipeline,
    crowns: RenderPipeline,
    /// One triangle per tree on High, shared by every view of this hill.
    forest: Option<(Buffer, u32)>,
    /// The vertices with `horizon` behind them, the indices and how many there are.
    pub mesh: Option<(Buffer, Buffer, u32)>,
    /// See [`baked`].
    map: Option<Texture>,
    tiles: Vec<Tile>,
    /// Indices of the tiles in view.
    seen: Vec<std::ops::Range<u32>>,
}
impl Range {
    pub fn new(d: &Device, layout: &PipelineLayout, depth_layout: &PipelineLayout) -> Self {
        let module = shader(
            d,
            concat!(include_str!("light.wgsl"), include_str!("range.wgsl")),
        );
        let ground = vertex_attr_array![0=>Float32x3,1=>Float32x3];
        let horizon = vertex_attr_array![2=>Float32];
        let layout_of = |array_stride, attributes| {
            Some(VertexBufferLayout {
                array_stride,
                step_mode: VertexStepMode::Vertex,
                attributes,
            })
        };
        let attrs = [layout_of(24, &ground), layout_of(4, &horizon)];
        let tree = vertex_attr_array![0=>Float32x4];
        let crowns = pipeline(
            d,
            &module,
            Some(layout),
            "crown",
            Some(("foliage", HDR.into())),
            &[layout_of(16, &tree)],
            Some((CompareFunction::Greater, true)),
            4,
        );
        let pipe = pipeline_culled(
            d,
            &module,
            Some(layout),
            "massif",
            Some(("alpine", HDR.into())),
            &attrs,
            Some((CompareFunction::GreaterEqual, false)),
            4,
            Some(Face::Back),
        );
        let depth = pipeline_culled(
            d,
            &module,
            Some(depth_layout),
            "massif_depth",
            None,
            &attrs,
            Some((CompareFunction::Greater, true)),
            4,
            Some(Face::Back),
        );
        Self {
            pipe,
            depth,
            crowns,
            forest: None,
            mesh: None,
            map: None,
            tiles: vec![],
            seen: vec![],
        }
    }
    /// Takes over another hill.
    pub fn take(&mut self, g: &Gpu, hill: &Hill, far: &Far, light: &mut Light) {
        self.tiles = far.tiles.clone();
        let upload = |contents, usage| {
            g.device.create_buffer_init(&util::BufferInitDescriptor {
                label: Some("high country"),
                contents,
                usage: usage | BufferUsages::STORAGE,
            })
        };
        // The stills read both parts as one list.
        let vertices = [
            bytemuck::cast_slice::<_, u8>(&far.vertices),
            bytemuck::cast_slice(&far.horizon),
        ];
        self.mesh = Some((
            upload(
                &vertices.concat(),
                BufferUsages::VERTEX | BufferUsages::COPY_DST,
            ),
            upload(bytemuck::cast_slice(&far.indices), BufferUsages::INDEX),
            far.indices.len() as u32,
        ));
        self.map = None;
        self.forest = None;
        if let (Hill::Mountain(w), Some((n, _))) = (hill, &far.map) {
            // How high trees grow, for the forest painted far away, in steps of
            // 10 m. 50 is the line for that valley, 255 no tree at all.
            let trees = match w.trees().is_empty() {
                true => 255,
                false => tree_line(w.mountain()),
            };
            let t = texture(
                &g.device,
                "terrain horizon",
                *n,
                *n,
                1,
                TextureFormat::Rgba8Unorm,
                1,
                TextureUsages::COPY_DST | TextureUsages::TEXTURE_BINDING,
            );
            light.baked(
                &g.device,
                &t.create_view(&Default::default()),
                lift(&**w) as f32,
                w.size() as f32,
                trees,
            );
            self.map = Some(t);
            self.shine(&g.queue, far);
        } else {
            light.open_sky(&g.device);
        }
    }

    /// Beyond the last tree models the runs still pass between the same trees.
    /// Upload once, including when switching to High on an already loaded hill.
    pub fn prepare_forest(&mut self, d: &Device, hill: &Hill, high: bool) {
        if !high {
            self.forest = None;
            return;
        }
        if self.forest.is_some() || self.map.is_none() {
            return;
        }
        let Some(world) = hill.world().filter(|w| !w.trees().is_empty()) else {
            return;
        };
        // A contiguous triangle list is cheaper on Metal than thousands of
        // three-vertex instances. Each corner needs only the root and height.
        let trees: Vec<_> = world
            .trees()
            .iter()
            .map(|t| [t.position.as_vec3().extend(t.height as f32); 3])
            .collect();
        let buffer = d.create_buffer_init(&util::BufferInitDescriptor {
            label: Some("distant forest"),
            contents: bytemuck::cast_slice(&trees),
            usage: BufferUsages::VERTEX,
        });
        self.forest = Some((buffer, 3 * trees.len() as u32));
    }

    /// Takes over the light on the hill it has.
    pub fn shine(&self, q: &Queue, far: &Far) {
        if let Some((vertices, ..)) = &self.mesh {
            let behind = size_of_val(&far.vertices[..]) as u64;
            q.write_buffer(vertices, behind, bytemuck::cast_slice(&far.horizon));
        }
        if let (Some(t), Some((n, map))) = (&self.map, &far.map) {
            q.write_texture(
                t.as_image_copy(),
                bytemuck::cast_slice(map),
                TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(n * 4),
                    rows_per_image: None,
                },
                t.size(),
            );
        }
    }

    /// Finds the tiles in view of `eye`. `vp` takes places relative to it to the screen.
    pub fn look(&mut self, eye: DVec3, vp: Mat4) {
        let planes = crate::objects::planes(vp);
        self.seen.clear();
        for tile in &self.tiles {
            let at = (tile.middle.as_dvec3() - eye).as_vec3();
            if planes
                .iter()
                .any(|p| p.truncate().dot(at) + p.w < -tile.radius)
            {
                continue;
            }
            match self.seen.last_mut() {
                Some(last) if last.end == tile.indices.start => last.end = tile.indices.end,
                _ => self.seen.push(tile.indices.clone()),
            }
        }
    }
    pub fn draw_depth(&self, p: &mut RenderPass) {
        self.draw_with(p, &self.depth);
    }
    pub fn draw(&self, p: &mut RenderPass) {
        self.draw_with(p, &self.pipe);
    }
    pub fn draw_forest(&self, p: &mut RenderPass) {
        if let Some((trees, count)) = &self.forest {
            p.set_pipeline(&self.crowns);
            p.set_vertex_buffer(0, trees.slice(..));
            p.draw(0..*count, 0..1);
        }
    }
    fn draw_with(&self, p: &mut RenderPass, pipe: &RenderPipeline) {
        let (v, i, _) = self.mesh.as_ref().unwrap();
        p.set_pipeline(pipe);
        // Six numbers of each vertex, then one of each.
        let horizon = v.size() / 7 * 6;
        p.set_vertex_buffer(0, v.slice(..horizon));
        p.set_vertex_buffer(1, v.slice(horizon..));
        p.set_index_buffer(i.slice(..), IndexFormat::Uint32);
        for part in &self.seen {
            p.draw_indexed(part.clone(), 0, 0..1);
        }
    }
}

// Sparse stands beyond the simulation boundary cover the continuation
// of the valley floor. A spatial query keeps this independent of map area.
pub fn fringe(
    cell: glam::IVec2,
    h: &dyn Terrain,
    visit: &mut dyn FnMut(&firn_sim::terrain::Obstacle),
) {
    use firn_sim::{
        math::Pcg32,
        terrain::{Obstacle, ObstacleKind},
    };
    if h.valley().is_none() {
        return;
    }
    let lift = lift(h);
    let size = h.bounds().max_x as f32;
    let c = cell.as_vec2() * 64. + 32.;
    if (c - size * 0.5).abs().max_element() < size * 0.5 - 900. {
        return;
    }

    for j in cell.y - 15..=cell.y + 15 {
        for i in cell.x - 15..=cell.x + 15 {
            // Squares inside the map have trees of their own.
            let inside = |i: i32| i >= 0 && ((i + 1) * 64) as f32 <= size;
            if inside(i) && inside(j) {
                continue;
            }
            let origin = Vec2::new(i as f32, j as f32) * 64.;
            if (origin + 32.).distance(c) > 950. {
                continue;
            }
            let mut r = Pcg32::new((i as u64).wrapping_mul(97831) ^ (j as u64), 51);
            let count = (55. * ease(noise(origin / 177.) + 0.45)) as u32;
            for _ in 0..count {
                let x = origin.x as f64 + r.range(0., 64.);
                let z = origin.y as f64 + r.range(0., 64.);
                let height = r.range(3., 18.);
                let variant = r.next_u32();
                if h.bounds().contains(x, z) {
                    continue;
                }
                let y = apron(h, x, z);
                if y - lift < 2200. && shore(Vec2::new(x as f32, z as f32), size) > 32. {
                    visit(&Obstacle {
                        kind: ObstacleKind::Tree,
                        position: glam::DVec3::new(x, y - 1., z),
                        height,
                        radius: 0.25,
                        variant,
                    });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagonal_shade_covers_partial_texels_without_changing_the_other_channels() {
        let n = 12;
        let mut rows: Vec<Vec<u8>> = (0..n)
            .map(|j| (0..n).map(|i| if i <= j { 255 } else { 0 }).collect())
            .collect();
        let mut map = vec![[0, 13, 27, 39]; n * n];
        let step = |v: &[u8]| v.windows(2).map(|p| p[0].abs_diff(p[1])).max().unwrap();
        assert_eq!(step(&rows[5]), 255);
        shade_map(&mut map, &mut rows);
        let line: Vec<_> = map[5 * n..6 * n].iter().map(|cell| cell[0]).collect();
        assert!(step(&line) < 100);
        assert_eq!((line[0], line[n - 1]), (255, 0));
        assert!(line.windows(2).all(|p| p[0] >= p[1]));
        assert!(map.iter().all(|cell| cell[1..] == [13, 27, 39]));
    }

    #[test]
    fn the_edge_of_a_ridges_shadow_is_as_straight_as_the_ridge() {
        // A ridge 80 m high along z on flat ground, with the sun 20 degrees up behind it
        // and off to one side, where no row of texels leads straight to it.
        let n = 129;
        let ridge = |i: usize| (80. - (i as f32 - 90.).abs() * 40.).max(0.);
        let heights: Vec<_> = (0..n * n).map(|k| ridge(k % n)).collect();
        let (side, up) = (0.3f32, 20f32.to_radians());
        let sun = Vec3::new(side.cos() * up.cos(), up.sin(), side.sin() * up.cos());
        // How far the shadow reaches from the ridge, m: whole texels and the part of one.
        let reach = |j: usize| {
            let row = hidden(&heights, n, 80., sun, j);
            row[40..90]
                .iter()
                .map(|&s| f32::from(s) / 255.)
                .sum::<f32>()
                * STEP as f32
        };
        let (first, expected) = (reach(20), 80. / up.tan() * side.cos());
        assert!((first - expected).abs() < 8., "{first} m, not {expected}");
        for j in 20..80 {
            assert!((reach(j) - first).abs() < 0.5, "row {j}: {} m", reach(j));
        }
        // On the sunny side there is none.
        assert!(
            hidden(&heights, n, 80., sun, 40)[95..]
                .iter()
                .all(|&s| s == 0)
        );
    }

    #[test]
    fn north_lake_fits_between_the_ski_area_and_the_divide() {
        let size = firn_world::mountain(firn_world::HOME).unwrap().size as f32;
        let basin = Vec2::new(3330., -865.);
        assert!(shore(basin, size) < -400.);
        let grid = Grid::new(size * 0.5);
        for x in (0..=size as i32).step_by(12) {
            let p = Vec2::new(x as f32, basin.y);
            assert_eq!(lake_floor(p.with_y(0.), size, 1870.), 1870.);
            assert!((lake_floor(p.with_y(-0.125), size, 1870.) - 1870.).abs() < 0.01);
            // Leave room for the trees and one whole coarse cell at either shore.
            assert!(shore(p.with_y(-300.), size) > 60.);
            for z in (-1600..0).step_by(12) {
                let q = p.with_y(z as f32);
                if shore(q, size) <= 0. {
                    assert_eq!(lake_floor(q, size, 1870.), 1598.);
                }
                if shore(q, size) < 32. {
                    assert_eq!(grid.backdrop(q - size * 0.5), 0.);
                }
            }
        }
    }

    #[test]
    fn village_bank_joins_even_a_low_floor_without_a_step() {
        let size = 5376.;
        for x in [2240., 2640.] {
            let at = |south| village_bank(Vec2::new(x, size + south), size, 1598.);
            for (end, step) in [(12., 0.125), (320., -0.125)] {
                assert_eq!(at(end), at(end - step));
                assert!((at(end + step) - at(end)).abs() < 0.01);
            }
        }
    }

    #[test]
    fn village_bank_stays_between_the_runs_and_lake_and_carries_the_trees() {
        let size = firn_world::mountain(firn_world::HOME).unwrap().size as f32;
        let lake = 1598.;
        let height = |p| village_bank(p, size, lake);
        for x in (1800..3000).step_by(4) {
            let edge = Vec2::new(x as f32, size);
            assert_eq!(height(edge), lake);
            assert_eq!(height(edge + Vec2::Y * shore(edge, size)), lake);
        }
        for (x, z) in [(2240., 82.), (2640., 115.)] {
            let peak = Vec2::new(x, size + z);
            assert!(height(peak) > firn_world::VALLEY as f32 + 15.);
            // At the middle of a coarse triangle's diagonal the surface
            // can miss the peak. The fringe buries each trunk one metre.
            let half = Vec2::new(12.8, -12.8);
            let chord = (height(peak - half) + height(peak + half)) * 0.5;
            assert!(height(peak) - chord < 1.);
        }
    }

    #[test]
    fn divide_has_a_steeper_valley_face_and_distinct_shoulders() {
        for peak in Divide::new(27).peaks {
            let height = |offset: Vec2| peak.height(peak.top + offset * 500.);
            let inward = height(-peak.outward);
            let outward = height(peak.outward);
            assert!(inward + 200. < outward && outward < peak.rise);
            let side = peak.outward.perp();
            assert!(height(side) + 100. < height(-side));
        }
    }

    #[test]
    fn outer_cells_and_their_normals_still_use_the_mountain() {
        let old = Grid::new(3328. / 2.);
        let half = 5376. / 2.;
        let grid = Grid::new(half);
        let axis = grid.axis();
        assert_eq!((old.step, old.dense, old.filter), (21., 2300., 2550.));
        assert_eq!((old.blend, old.erosion), (3500., 3700.));
        assert!(old.backdrop(Vec2::splat(half)) > 0.08);
        assert!(axis.len() <= old.axis().len());
        let edge = axis.partition_point(|&v| v < half);
        assert_eq!(axis[edge], half);
        let margin = axis[edge + 2];
        assert_eq!(margin - half, 2. * grid.step);
        assert!(margin < grid.filter);
        let corner = Vec2::splat(margin);
        assert_eq!(grid.backdrop(corner), 0.);
        assert!(corner.length() < grid.erosion);
        assert_eq!(grid.backdrop(Vec2::X * 6000.), 1.);
    }

    #[test]
    fn back_slope_hides_the_edge_from_above_the_summit() {
        // At any bearing, even from the nearest playable corner, the ray
        // to the highest edge must pass below the lowest back slope.
        let half = 5376. / 2.;
        let eye = 4800.;
        let axis = Grid::new(half).axis();
        let back = axis[axis.partition_point(|&v| v <= BACK_SLOPE) - 1];
        let edge = *axis.last().unwrap();
        let fraction = (back - half) / (edge - half);
        for seed in [83, 121, 216] {
            let divide = Divide::new(seed);
            let rim = |r: f32| {
                axis.iter()
                    .filter(move |v| v.abs() <= r)
                    .flat_map(move |&v| {
                        [
                            Vec2::new(r, v),
                            Vec2::new(v, r),
                            Vec2::new(-r, v),
                            Vec2::new(v, -r),
                        ]
                    })
            };
            let high = rim(edge).map(|p| divide.height(p)).fold(f32::MIN, f32::max);
            let low = rim(back).map(|p| divide.height(p)).fold(f32::MAX, f32::min);
            assert!(low > eye + (high - eye) * fraction);
        }
    }

    #[test]
    fn distant_piste_keeps_both_sides_of_a_bend_between_posts() {
        assert_eq!(piste_coverage(|_, _| false), 0);
        assert_eq!(piste_coverage(|_, _| true), 255);
        // A bank halfway to the next lighting post contributes on either axis.
        let bank = piste_coverage(|x, _| x >= 4.);
        assert_eq!(bank, 80);
        assert_eq!(piste_coverage(|_, z| z <= -4.), bank);
        assert_eq!(piste_coverage(|x, _| x < 4.), 255 - bank);
        assert_eq!(piste_coverage(|x, z| x >= 4. && z >= 4.), 25);
    }

    #[test]
    fn tiles_hold_every_triangle_once() {
        let n = 2 * TILE + 8;
        let at = |i: usize| {
            let (x, z) = (i % n, i / n);
            [x as f32 * 20., (x.abs_diff(z) % 7) as f32, z as f32 * 20.]
        };
        let vertices: Vec<[f32; 6]> = (0..n * n)
            .map(|i| std::array::from_fn(|k| at(i).get(k).copied().unwrap_or(0.)))
            .collect();
        let (indices, tiles) = tiles(&vertices, n, true);
        assert_eq!(tiles.len(), 9);
        let faces: std::collections::HashSet<_> = indices.as_chunks::<3>().0.iter().collect();
        assert_eq!(faces.len(), 2 * (n - 1) * (n - 1));
        assert_eq!(indices.len(), 3 * faces.len());
        let mut turned = 0;
        for &[a, b, c] in faces {
            if c == a + n as u32 + 1 {
                turned += 1;
            }
            let edge = |i: u32| Vec3::from(at(i as usize)) - Vec3::from(at(a as usize));
            assert!(edge(b).cross(edge(c)).y > 0.);
        }
        assert!(turned > 0 && turned < (n - 1).pow(2));
        for tile in &tiles {
            for &i in &indices[tile.indices.start as usize..tile.indices.end as usize] {
                assert!(tile.middle.distance(Vec3::from(at(i as usize))) <= tile.radius - 180.);
            }
        }
    }
    #[test]
    fn relief_filter_preserves_faces_and_suppresses_subcell_channels() {
        let axis = [
            -8400., -7800., -7200., -120., -60., 0., 60., 120., 7200., 7800., 8400.,
        ];
        let n = axis.len();
        let mut field = vec![70.; n * n];
        for row in field.chunks_mut(n) {
            row[5] = 120.;
        }
        filter_relief(&mut field, &axis, 2550.);
        assert_eq!(field[5 * n + 5], 120.);
        assert!(field[n + 5] < 95.);
        assert!(field[n + 4] > 70.);
        assert!(field.iter().all(|v| (69.99..=120.01).contains(v)));
    }
    #[test]
    fn gullies_collect_snow_on_a_stretched_grid_and_spurs_shed_it() {
        let axis = [6000., 6030., 6110.];
        let mut h: Vec<_> = (0..9).map(|i| axis[i % 3] - axis[i / 3]).collect();
        assert_eq!(shelter(&h, &axis, 1, 1, 3700.), 0.);
        h[4] -= 10.;
        assert!(shelter(&h, &axis, 1, 1, 3700.) > 0.8);
        h[4] += 20.;
        assert!(shelter(&h, &axis, 1, 1, 3700.) < -0.8);
    }

    #[test]
    fn converging_streams_cut_deeper_than_parallel_runoff() {
        let axis = [6000., 6100., 6200., 6300., 6400., 6500., 6600.];
        let n = axis.len();
        let channel = |bank: f32| {
            let mut h: Vec<_> = (0..n * n)
                .map(|i| 3000. - (i % n) as f32 * 60. + (i / n).abs_diff(3) as f32 * bank)
                .collect();
            erode(&mut h, &axis, 3700.);
            h[3 * n + 3]
        };
        assert!(channel(95.) < channel(0.) - 10.);
    }

    #[test]
    fn drainage_cuts_channels_without_raising_outlet_or_editing_play_area() {
        let axis = [-6000., -3000., 0., 3000., 6000., 9000., 12000.];
        let n = axis.len();
        let mut h: Vec<_> = (0..n * n)
            .map(|i| 3000. - (i % n) as f32 * 70. + (i / n).abs_diff(2) as f32 * 90.)
            .collect();
        let old = h.clone();
        erode(&mut h, &axis, 3700.);
        for (i, y) in h.iter().enumerate() {
            assert!(y.is_finite() && *y <= old[i]);
            if i % n == n - 1 || Vec2::new(axis[i % n], axis[i / n]).length() <= 3700. {
                assert_eq!(*y, old[i]);
            }
        }
        assert!(h[2 * n + 4] < old[2 * n + 4]);
    }
}
