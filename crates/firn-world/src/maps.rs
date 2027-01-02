use crate::{
    Mountainside, World,
    generate::{CLEAR, noise},
};
use firn_sim::{
    math::{Pcg32, TAU, atan, atan2, cos, hypot, sin, smoothstep},
    terrain::{Obstacle, ObstacleKind},
};
use glam::DVec3;

/// 4 m grid. Radians, compass bearings from north, positive Laplacian
/// for hollows. Exposure starts at north.
#[derive(Default, Clone, Copy)]
pub struct Land {
    pub slope: f32,
    pub aspect: f32,
    pub curvature: f32,
    pub exposure: [i8; 8],
    pub tree_density: f32,
    pub rock: f32,
}
pub(crate) fn derive(side: &Mountainside) -> Vec<Land> {
    let (n, m) = (side.n(), side.m());
    let trees = &side.mountain.trees;
    let seed = side.mountain.seed;
    let ground: Vec<_> = (0..m * m)
        .map(|k| side.ground[k / m * 2 * n + k % m * 2])
        .collect();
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
            tree_density: density as f32,
            rock: smoothstep(BARE.0, BARE.1, slope.to_degrees()) as f32,
        })
    }
    #[cfg(not(target_arch = "wasm32"))]
    if side.mountain.id == crate::horseshoe::ID {
        crate::horseshoe::groves(side, &mut land);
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
/// `steep` in `light.wgsl` draws rock where hardly any snow is left.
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
            let near = |(a, b): (f64, f64)| hypot(x - a, z - b) < if tree { 45. } else { 90. };
            if mountain.drops.iter().any(|d| !d.itinerary && near(d.at)) {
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
            let variant = rng.next_u32();
            // Only now, so that one tree less leaves all others where they are.
            if world.rails.need(x, z, radius) || world.lakes.exit_lane(x, z, radius) {
                continue;
            }
            p.bins[cell(z, side) * side + cell(x, side)].push((kind, list.len()));
            list.push(Obstacle {
                kind,
                position,
                radius,
                height,
                variant,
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
