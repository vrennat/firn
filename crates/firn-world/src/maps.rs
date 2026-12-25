use crate::{
    Mountainside, World,
    generate::{CLEAR, flow, noise},
};
use firn_sim::{
    math::{Pcg32, TAU, atan, atan2, cos, lerp, sin, smoothstep},
    terrain::{Obstacle, ObstacleKind},
};
use glam::DVec3;

/// Posts of the horizon map along each side of a square of `size` metres.
pub(crate) fn horizon_posts(size: usize) -> usize {
    size / 8 + 1
}
pub(crate) type Horizon = [u8; 16];
/// 4 m grid. Radians, compass bearings from north, positive Laplacian
/// for hollows, contributing area in m². Exposure starts at north.
#[derive(Default, Clone, Copy)]
pub struct Land {
    pub slope: f32,
    pub aspect: f32,
    pub curvature: f32,
    pub exposure: [i8; 8],
    pub flow: f32,
    pub tree_density: f32,
    pub rock: f32,
}
pub(crate) fn skyline(side: &Mountainside) -> Vec<Horizon> {
    let (n, h) = (side.n(), horizon_posts(side.mountain.size));
    // Just past the far corner.
    let reach = side.mountain.size as f64 * 4540. / 3200.;
    let rays: [Vec<_>; 16] = std::array::from_fn(|i| {
        let a = i as f64 * TAU / 16.;
        let mut ray = vec![];
        let mut d = 4.;
        while d < reach {
            let x = (d * sin(a) * 0.5).round() as i32;
            let z = (-d * cos(a) * 0.5).round() as i32;
            ray.push((x, z, 0.5 / ((x * x + z * z) as f32).sqrt()));
            d += 2. + 0.105 * d;
        }
        ray
    });
    let mut horizon = vec![[0; 16]; h * h];
    for (k, node) in horizon.iter_mut().enumerate() {
        let (i, j) = ((k % h * 4) as i32, (k / h * 4) as i32);
        let y = side.ground[j as usize * n + i as usize];
        for (b, r) in rays.iter().enumerate() {
            let mut slope = 0f32;
            for &(dx, dz, inv) in r {
                let (x, z) = ((i + dx) as usize, (j + dz) as usize);
                if x >= n || z >= n {
                    break;
                }
                slope = slope.max((side.ground[z * n + x] - y) * inv);
            }
            node[b] = (atan(slope as f64) * 1020. / TAU).round() as u8;
        }
    }
    horizon
}
pub(crate) fn derive(side: &Mountainside) -> Vec<Land> {
    let (n, m) = (side.n(), side.m());
    let trees = &side.mountain.trees;
    let seed = side.mountain.seed;
    let ground: Vec<_> = (0..m * m)
        .map(|k| side.ground[k / m * 2 * n + k % m * 2])
        .collect();
    // Subsampling can skip a narrow outlet. Recondition the drainage
    // surface without changing the measured local slope and curvature.
    let mut drainage = ground.clone();
    crate::generate::drain(&mut drainage, m);
    let catchment = flow(&drainage, m);
    let directions: [_; 8] = std::array::from_fn(|i| {
        let a = i as f64 * TAU / 8.;
        (
            (sin(a) * 14.).round() as isize,
            (-cos(a) * 14.).round() as isize,
        )
    });
    let mut land = Vec::with_capacity(m * m);
    for k in 0..m * m {
        let (i, j) = (k % m, k / m);
        let (x, z) = ((i * 4) as f64, (j * 4) as f64);
        let y = ground[k] as f64;
        let at = |di, dj| {
            ground[j.saturating_add_signed(dj).min(m - 1) * m
                + i.saturating_add_signed(di).min(m - 1)] as f64
                - y
        };
        let (a, b, c, d) = (at(-1, 0), at(1, 0), at(0, -1), at(0, 1));
        let (dx, dz) = ((b - a) / 8., (d - c) / 8.);
        let slope = atan((dx * dx + dz * dz).sqrt());
        let curvature = (a + b + c + d) / 16.;
        let exposure = directions
            .map(|(u, v)| ((-at(u, v) / 32. - curvature * 2.).clamp(-1., 1.) * 127.) as i8);
        let forest =
            noise(seed ^ 101, x / 94., z / 124.) + 0.44 * noise(seed ^ 72, x / 31., z / 26.);
        let density = if side.mask[k] & CLEAR != 0 {
            0.
        } else {
            smoothstep(trees.none, trees.full, y)
                * smoothstep(0.85, 0.48, slope)
                * smoothstep(-0.39, 0.61, forest)
                * trees.south.map_or(1., |(a, b)| smoothstep(b, a, z))
                * trees.density
        };
        land.push(Land {
            slope: slope as f32,
            aspect: atan2(-dx, dz).rem_euclid(TAU) as f32,
            curvature: curvature as f32,
            exposure,
            flow: catchment[k] * 16.,
            tree_density: density as f32,
            rock: smoothstep(BARE.0, BARE.1, slope.to_degrees()) as f32,
        })
    }
    land
}

/// Trees and rocks are kept in squares this wide, m.
const BIN: usize = 32;
const MAX_RADIUS: f64 = 2.5;
fn cell(v: f64, side: usize) -> usize {
    ((v / BIN as f64) as usize).min(side - 1)
}
#[derive(Default)]
pub(crate) struct Placement {
    pub trees: Vec<Obstacle>,
    pub rocks: Vec<Obstacle>,
    /// Squares along each side.
    side: usize,
    bins: Vec<Vec<(ObstacleKind, usize)>>,
}
/// Slopes from which snow no longer covers the ground, and where none holds, degrees.
/// Playtest, 2026-12-24: "too much rocky and bare mountain surface". `snow.wgsl` draws
/// rock from the same slopes on.
const BARE: (f64, f64) = (55., 66.);

/// Where a loose rock still lies, as a slope in radians: 43 degrees.
const STEEPEST: f32 = 0.75;

impl Placement {
    pub fn build(world: &World) -> Self {
        let (n, m) = (world.side.n(), world.side.m());
        let mountain = world.mountain();
        let side = mountain.size / BIN;
        let mut p = Self {
            side,
            bins: vec![vec![]; side * side],
            ..Self::default()
        };
        let mut rng = Pcg32::new(mountain.seed, 37);
        for k in 0..(m - 1) * (m - 1) {
            let (i, j) = (k % (m - 1), k / (m - 1));
            let x = i as f64 * 4. + rng.range(0.72, 3.28);
            let z = j as f64 * 4. + rng.range(0.72, 3.28);
            let index = j * m + i;
            if [index, index + 1, index + m, index + m + 1]
                .iter()
                .any(|&l| world.side.mask[l] & CLEAR != 0)
            {
                continue;
            }
            let land = world.land[index];
            let u = rng.unit() as f32;
            let tree = u < land.tree_density * 0.38;
            if !tree && u >= (land.tree_density * 0.38 + 0.0006 + 0.055 * land.rock) {
                continue;
            }
            // Loose rocks do not stay on a face. Their snow caps would hang in the air.
            if !tree && land.slope > STEEPEST {
                continue;
            }
            let near = |(a, b): (f64, f64)| (x - a).hypot(z - b) < if tree { 45. } else { 90. };
            if mountain.drops.iter().any(|d| near(d.at)) {
                continue;
            }
            if world.props.taken(x, z) {
                continue;
            }
            let y = crate::sample::sample(&world.grid, n, x, z).height;
            let (list, kind, radius, height) = if tree {
                (
                    &mut p.trees,
                    ObstacleKind::Tree,
                    rng.range(0.12, 0.43),
                    rng.range(4., 17.),
                )
            } else {
                (
                    &mut p.rocks,
                    ObstacleKind::Rock,
                    rng.range(0.75, MAX_RADIUS),
                    0.,
                )
            };
            let position = DVec3::new(x, y + if tree { 0. } else { 0.42 * radius }, z);
            p.bins[cell(z, side) * side + cell(x, side)].push((kind, list.len()));
            list.push(Obstacle {
                kind,
                position,
                radius,
                height,
                variant: rng.next_u32(),
            })
        }
        p
    }
    pub fn visit(&self, x: f64, z: f64, r: f64, visit: &mut dyn FnMut(&Obstacle)) {
        let extent = r + MAX_RADIUS;
        let cells = |v: f64| cell(v - extent, self.side)..=cell(v + extent, self.side);
        for j in cells(z) {
            for i in cells(x) {
                for &(kind, id) in &self.bins[j * self.side + i] {
                    let o = match kind {
                        ObstacleKind::Tree => &self.trees[id],
                        ObstacleKind::Rock => &self.rocks[id],
                    };
                    if (o.position.x - x).powi(2) + (o.position.z - z).powi(2)
                        <= (r + o.radius).powi(2)
                    {
                        visit(o)
                    }
                }
            }
        }
    }
}
impl World {
    /// Approximate terrain horizon above horizontal, radians. Solar azimuth
    /// is a clockwise compass bearing in radians. Bilinear in space and
    /// periodic linear interpolation between 16 rays at 8 m posts.
    pub fn horizon(&self, x: f64, z: f64, azimuth: f64) -> f32 {
        let q = azimuth.rem_euclid(TAU) * 16. / TAU;
        let b = q as usize % 16;
        let mut sum = 0.;
        for (k, w) in crate::weights(x, z, 8., horizon_posts(self.mountain().size)) {
            let h = self.horizon[k];
            sum += w * lerp(h[b] as f64, h[(b + 1) % 16] as f64, q.fract());
        }
        (sum * TAU / 1020.) as f32
    }
    pub fn sun_visibility(&self, x: f64, z: f64, azimuth: f64, elevation: f64) -> f32 {
        smoothstep(
            -0.009,
            0.009,
            elevation - self.horizon(x, z, azimuth) as f64,
        ) as f32
    }
}
