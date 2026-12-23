use crate::{
    M, Mountainside, N, World,
    generate::{CLEAR, flow, noise},
};
use firn_sim::{
    math::{Pcg32, TAU, atan, atan2, cos, lerp, sin, smoothstep},
    terrain::{Obstacle, ObstacleKind},
};
use glam::DVec3;

pub(crate) const H: usize = 401;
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
    let rays: [Vec<_>; 16] = std::array::from_fn(|i| {
        let a = i as f64 * TAU / 16.;
        let mut ray = vec![];
        let mut d = 4.;
        while d < 4540. {
            let x = (d * sin(a) * 0.5).round() as i32;
            let z = (-d * cos(a) * 0.5).round() as i32;
            ray.push((x, z, 0.5 / ((x * x + z * z) as f32).sqrt()));
            d += 2. + 0.105 * d;
        }
        ray
    });
    let mut horizon = vec![[0; 16]; H * H];
    for (k, node) in horizon.iter_mut().enumerate() {
        let (i, j) = ((k % H * 4) as i32, (k / H * 4) as i32);
        let y = side.ground[j as usize * N + i as usize];
        for (b, r) in rays.iter().enumerate() {
            let mut slope = 0f32;
            for &(dx, dz, inv) in r {
                let (x, z) = ((i + dx) as usize, (j + dz) as usize);
                if x >= N || z >= N {
                    break;
                }
                slope = slope.max((side.ground[z * N + x] - y) * inv);
            }
            node[b] = (atan(slope as f64) * 1020. / TAU).round() as u8;
        }
    }
    horizon
}
pub(crate) fn derive(side: &Mountainside) -> Vec<Land> {
    let ground: Vec<_> = (0..M * M)
        .map(|k| side.ground[k / M * 2 * N + k % M * 2])
        .collect();
    // Subsampling can skip a narrow outlet. Recondition the drainage
    // surface without changing the measured local slope and curvature.
    let mut drainage = ground.clone();
    crate::generate::drain(&mut drainage, M);
    let catchment = flow(&drainage, M);
    let directions: [_; 8] = std::array::from_fn(|i| {
        let a = i as f64 * TAU / 8.;
        (
            (sin(a) * 14.).round() as isize,
            (-cos(a) * 14.).round() as isize,
        )
    });
    let mut land = Vec::with_capacity(M * M);
    for k in 0..M * M {
        let (i, j) = (k % M, k / M);
        let (x, z) = ((i * 4) as f64, (j * 4) as f64);
        let y = ground[k] as f64;
        let at = |di, dj| {
            ground[j.saturating_add_signed(dj).min(M - 1) * M
                + i.saturating_add_signed(di).min(M - 1)] as f64
                - y
        };
        let (a, b, c, d) = (at(-1, 0), at(1, 0), at(0, -1), at(0, 1));
        let (dx, dz) = ((b - a) / 8., (d - c) / 8.);
        let slope = atan((dx * dx + dz * dz).sqrt());
        let curvature = (a + b + c + d) / 16.;
        let exposure = directions
            .map(|(u, v)| ((-at(u, v) / 32. - curvature * 2.).clamp(-1., 1.) * 127.) as i8);
        let forest = noise(side.seed ^ 101, x / 94., z / 124.)
            + 0.44 * noise(side.seed ^ 72, x / 31., z / 26.);
        let density = if side.mask[k] & CLEAR != 0 {
            0.
        } else {
            smoothstep(2240., 1990., y)
                * smoothstep(0.85, 0.48, slope)
                * smoothstep(-0.39, 0.61, forest)
                * smoothstep(3150., 2880., z)
        };
        land.push(Land {
            slope: slope as f32,
            aspect: atan2(-dx, dz).rem_euclid(TAU) as f32,
            curvature: curvature as f32,
            exposure,
            flow: catchment[k] * 16.,
            tree_density: density as f32,
            rock: smoothstep(45., 55., slope.to_degrees()) as f32,
        })
    }
    land
}

const B: usize = 100;
const MAX_RADIUS: f64 = 2.5;
fn cell(v: f64) -> usize {
    ((v / 32.) as usize).min(B - 1)
}
#[derive(Default)]
pub(crate) struct Placement {
    pub trees: Vec<Obstacle>,
    pub rocks: Vec<Obstacle>,
    bins: Vec<Vec<(ObstacleKind, usize)>>,
}
impl Placement {
    pub fn build(world: &World) -> Self {
        let mut p = Self {
            bins: vec![vec![]; B * B],
            ..Self::default()
        };
        let mut rng = Pcg32::new(world.side.seed, 37);
        for k in 0..(M - 1) * (M - 1) {
            let (i, j) = (k % (M - 1), k / (M - 1));
            let x = i as f64 * 4. + rng.range(0.72, 3.28);
            let z = j as f64 * 4. + rng.range(0.72, 3.28);
            let index = j * M + i;
            if [index, index + 1, index + M, index + M + 1]
                .iter()
                .any(|&l| world.side.mask[l] & CLEAR != 0)
            {
                continue;
            }
            let m = world.land[index];
            let u = rng.unit() as f32;
            let tree = u < m.tree_density * 0.38;
            if !tree && u >= (m.tree_density * 0.38 + 0.0006 + 0.055 * m.rock) {
                continue;
            }
            if world
                .side
                .drops
                .iter()
                .any(|&(_, a, b)| (x - a).powi(2) + (z - b).powi(2) < 45. * 45.)
            {
                continue;
            }
            let y = crate::sample::sample(&world.grid, N, x, z).height;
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
            p.bins[cell(z) * B + cell(x)].push((kind, list.len()));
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
        for j in cell(z - extent)..=cell(z + extent) {
            for i in cell(x - extent)..=cell(x + extent) {
                for &(kind, id) in &self.bins[j * B + i] {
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
        for (k, w) in crate::weights(x, z, 8., H) {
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
