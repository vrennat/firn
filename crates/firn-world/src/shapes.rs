//! Shapes the snow beside the marked lines: crests, rises, creek beds and wind
//! drifts. In the middle of a line only a quarter of the drifts is left, as a swell.
use crate::{
    Mountain,
    generate::{CARVED, GROOM, noise},
    scenery::{Lines, Model, OPEN, Scenery, Shape, beside, turned},
};
use firn_sim::math::{hypotf, lerp, sin, smoothstep};
use glam::DVec2;

/// How much of the drifts is left in the middle of a line, below its opening.
const UNDERFOOT: f64 = 0.25;

/// Heights every 2 m, `n` to a row, and what was done to the ground every 4 m.
pub(crate) struct Snowscape<'a> {
    pub h: &'a mut [f32],
    pub mask: &'a mut [u8],
    pub n: usize,
}
impl Snowscape<'_> {
    /// Snow keeps the edges of the shape at post `k`.
    fn keep(&mut self, k: usize) {
        let m = self.n.div_ceil(2);
        self.mask[k / self.n / 2 * m + k % self.n / 2] |= CARVED;
    }
    fn ground(&self, p: DVec2) -> f64 {
        let near = crate::weights(p.x, p.y, 2., self.n);
        near.iter().map(|&(k, w)| f64::from(self.h[k]) * w).sum()
    }

    // Write the relief into the snow grid, after grading. Both the skis
    // and the mesh then see exactly the same banks, even across a restart.
    fn strip(
        &mut self,
        (at, down): (DVec2, DVec2),
        length: f64,
        width: f64,
        height: impl Fn(f64, f64) -> f64,
    ) {
        self.each(at, length * 0.5 + width, |land, k, p| {
            let along = (p - at).dot(down) + length * 0.5;
            let across = (p - at).perp_dot(down);
            if !(0. ..length).contains(&along) || across.abs() >= width {
                return;
            }
            let fade = smoothstep(width, width * 0.6, across.abs());
            let rise = fade * height(along, across);
            if rise.abs() > 0.0001 {
                land.h[k] += rise as f32;
                land.keep(k);
            }
        });
    }
    /// Ease the banks where graded runs cross. A symmetric stencil keeps
    /// the fall of a plane. Read each pass before applying it so that a turn
    /// heading west is treated the same as one heading east.
    fn junction(&mut self, at: DVec2, radius: f64) {
        let mut edits = Vec::new();
        for step in [1, 2, 3, 4, 3, 2, 1] {
            self.each(at, radius, |land, k, p| {
                let n = land.n;
                let (x, z) = (k % n, k / n);
                if x < step || z < step || x + step >= n || z + step >= n {
                    return;
                }
                let blend = smoothstep(radius, radius * 0.48, p.distance(at));
                if blend > 0. {
                    let h = |i: usize| f64::from(land.h[i]);
                    let mean =
                        (h(k - step) + h(k + step) + h(k - n * step) + h(k + n * step)) * 0.25;
                    edits.push((k, lerp(h(k), mean, 0.65 * blend) as f32));
                }
            });
            for (k, y) in edits.drain(..) {
                self.h[k] = y;
            }
        }
    }

    /// Calls `visit` with every post within `reach` of `at` along each axis.
    fn each(&mut self, at: DVec2, reach: f64, mut visit: impl FnMut(&mut Self, usize, DVec2)) {
        let n = self.n;
        let posts = |c: f64| {
            (((c - reach) * 0.5).max(0.) as usize)..=(((c + reach) * 0.5) as usize).min(n - 1)
        };
        for j in posts(at.y) {
            for i in posts(at.x) {
                visit(self, j * n + i, DVec2::new(i as f64 * 2., j as f64 * 2.));
            }
        }
    }
}

/// How much wider the bank of a creek toward the line is than the far one.
const RAMP: f64 = 2.6;

pub(crate) fn sculpt(mountain: &Mountain, land: &mut Snowscape) {
    let scenery = &mountain.scenery;
    let seed = mountain.seed;
    if *scenery == Scenery::default() {
        return;
    }
    let lines = Lines::new(mountain, land.n.div_ceil(2));
    if scenery.drifts > 0. {
        drift(mountain, &lines, land);
    }
    for shape in &scenery.shapes {
        match *shape {
            Shape::Junction(spot, radius) => land.junction(spot.find(mountain).0, radius),
            Shape::Moguls(spot, length, width, height) => {
                land.strip(spot.find(mountain), length, width, |s, x| {
                    moguls(seed, length, height, s, x)
                });
            }
            Shape::Rollers(spot, count, spacing, width, height) => {
                land.strip(
                    spot.find(mountain),
                    spacing * count as f64,
                    width,
                    |s, _| {
                        let phase = std::f64::consts::PI * s / spacing;
                        height * sin(phase).powi(2)
                    },
                );
            }
            Shape::Rib(spot, length, width, height, turn) => {
                let (at, down) = spot.find(mountain);
                // The steep side looks at the line.
                let near = match spot {
                    crate::scenery::Spot::By(_, _, side) if side < 0. => 1.,
                    _ => -1.,
                };
                let axis = turned(down, turn);
                let left = DVec2::new(axis.y, -axis.x);
                land.each(at, length * 0.5 + 2. * width, |land, k, p| {
                    let (run, side) = ((p - at).dot(axis), (p - at).dot(left) * near);
                    let wander = 0.32 * width * noise(seed ^ 57, run / 19., at.x);
                    let side = side + wander;
                    let along = 2. * run.abs() / length;
                    let crest = smoothstep(1., 0.45, along)
                        * (0.8 + 0.3 * noise(seed ^ 58, run / 13., at.y));
                    let slope = if side > 0. {
                        side / (0.5 * width)
                    } else {
                        -side / (1.7 * width)
                    };
                    let t = (1. - slope).max(0.);
                    // Straight to the crest, eased out at the foot.
                    let rise = height * crest * t * smoothstep(0., 0.35, t);
                    land.h[k] += (rise * open(&lines, p)) as f32;
                    if rise > 0.3 {
                        land.keep(k);
                    }
                });
            }
            Shape::Knoll(spot, radius, height) => {
                let (at, _) = spot.find(mountain);
                let top = land.ground(at) + height;
                land.each(at, 1.25 * radius, |land, k, p| {
                    let edge = radius * (1. + 0.14 * noise(seed ^ 59, p.x / 9., p.y / 9.));
                    let d = p.distance(at) / edge;
                    let t = smoothstep(1., 0.62, d) * open(&lines, p);
                    let level = top - 0.8 * d * d;
                    land.h[k] = lerp(f64::from(land.h[k]), level, t) as f32;
                });
            }
            Shape::Creek(line, from, to, side, width, depth) => {
                let mut near = std::collections::BTreeMap::new();
                for at in (from..to).step_by(2) {
                    let along = at as f64;
                    let bend = 0.55 * width * (sin(along / 23.) + 0.6 * sin(along / 9.7 + side));
                    let (p, down) = beside(mountain, line, at, side + bend);
                    let home = DVec2::new(-down.y, down.x) * side.signum();
                    let end = smoothstep(from as f64, from as f64 + 40., along)
                        * smoothstep(to as f64, to as f64 - 40., along);
                    land.each(p, RAMP * width, |_, k, q| {
                        // An undercut bank over a flat bed. The one toward the line
                        // is a ramp, so that whoever drops in can ski out again.
                        let over = (q - p).dot(home).max(0.) * (1. - 1. / RAMP);
                        let t = (q - home * over).distance_squared(p) / (width * width);
                        let cut = depth * end * smoothstep(0., 0.62, 1. - t);
                        let best = near.entry(k).or_insert(0_f64);
                        *best = best.max(cut * open(&lines, q));
                    });
                }
                for (k, cut) in near {
                    land.h[k] -= cut as f32;
                    land.keep(k);
                }
            }
        }
    }
    let houses = scenery.places.iter().filter_map(|p| {
        let radius = p.what.pad()? * p.size;
        Some((p.at.find(mountain).0, radius))
    });
    for (at, radius) in houses {
        level(&lines, at, radius, land);
    }
    let radius = Model::Station.pad().unwrap();
    for lift in &scenery.lifts {
        let along = (DVec2::from(lift.to) - DVec2::from(lift.from)).normalize_or(DVec2::Y);
        for (point, terminal) in [(lift.from, lift.from_station), (lift.to, lift.to_station)] {
            let at = point.into();
            if terminal.model() != Model::Station {
                level(&lines, at, radius, land);
                continue;
            }
            // Blend the approach over 18 m. Keep two fifths of the hillside
            // grade through the ski lane so an uphill approach cannot hit a
            // sharp lip. Flatten more of the bank under the cabin floors.
            let floor = land.ground(at);
            // A gentle approach can end right against a cliff. Carry its
            // grade through the drive, then blend back into the cliff on
            // the short side. Keep this strip clear of marked runs.
            let rise = floor - land.ground(at - along * 12.);
            let bank = land.ground(at + along * 12.) - floor;
            let cliff = point == lift.to && rise.abs() < 3. && bank.abs() > 10.;
            let reach = if cliff { 29. } else { radius * 4. };
            land.each(at, reach, |land, k, p| {
                let side = along.perp_dot(p - at).abs();
                let cut = 1. - 0.4 * smoothstep(6., 0., side);
                let free = open(&lines, p);
                let t = smoothstep(4., 0., p.distance(at) / radius) * cut * free;
                let mut y = lerp(f64::from(land.h[k]), floor, t);
                if cliff {
                    let z = along.dot(p - at);
                    // Ease a climb well before the drive. Where the
                    // ground falls away, extending that same bench
                    // uphill would put a second lip at its entrance.
                    let entry = if bank > 0. {
                        smoothstep(27., 19., -z)
                    } else {
                        smoothstep(14., 8., -z)
                    };
                    let lane = entry * smoothstep(16., 6., z) * smoothstep(10., 4., side);
                    y = lerp(y, floor + rise / 12. * z, lane * free);
                }
                land.h[k] = y as f32;
            });
        }
    }
}

/// Alternating left and right piles with a continuous trough between
/// them. Vary the spacing and crown so the skier can't bounce in time
/// with a perfectly repeating row. Ease both ends back to level snow.
fn moguls(seed: u64, length: f64, height: f64, s: f64, x: f64) -> f64 {
    let toe = smoothstep(0., 10., s.min(length - s));
    let row = s + 1.35 * noise(seed, x / 9., s / 13.);
    let line = x + 0.9 * noise(seed ^ 1, x / 10., s / 14.);
    let bump = sin(row * 0.79) * sin(line * 0.87);
    let crest = 0.95 + 0.18 * noise(seed ^ 2, x / 4., s / 5.);
    height * toe * crest * (0.5 * bump + 0.13 * (bump * bump - 0.25))
}

/// Digs level ground for a house into the slope.
fn level(lines: &Lines, at: DVec2, radius: f64, land: &mut Snowscape) {
    let floor = land.ground(at);
    land.each(at, 1.9 * radius, |land, k, p| {
        let t = smoothstep(1.9, 1., p.distance(at) / radius) * open(lines, p);
        land.h[k] = lerp(f64::from(land.h[k]), floor, t) as f32;
    });
}

/// 0 in the middle of a line and at a jump, 1 beside them.
fn open(lines: &Lines, p: DVec2) -> f64 {
    smoothstep(OPEN - 2., OPEN + 7., lines.off(p.x, p.y)) * lines.free(p.x, p.y)
}
/// Long, low crests that run down the slope at a slant, steep on their west side,
/// which lies in shade while the sun is low. A skier crosses them slowly, so that
/// they are felt as a gentle swell.
fn drift(mountain: &Mountain, lines: &Lines, land: &mut Snowscape) {
    let (height, seed) = (mountain.scenery.drifts, mountain.seed);
    let starts: Vec<_> = mountain
        .drops
        .iter()
        .filter(|d| !d.itinerary)
        .map(|d| DVec2::from(d.at))
        .collect();
    let n = land.n;
    let bed = land.h.to_vec();
    let m = n.div_ceil(2);
    // The groomer has levelled the pistes. 0 on one, 1 some metres beside it.
    let wild: Vec<f32> = (0..m * m)
        .map(|k| {
            let around = |c: usize| c.saturating_sub(4)..(c + 5).min(m);
            let near = around(k / m).flat_map(|j| around(k % m).map(move |i| j * m + i));
            let groomed = near.filter(|&k| land.mask[k] & GROOM != 0).count();
            1. - smoothstep(0., 12., groomed as f64) as f32
        })
        .collect();
    for j in 2..n - 2 {
        for i in 2..n - 2 {
            let k = j * n + i;
            let (x, z) = (i as f64 * 2., j as f64 * 2.);
            let off = lines.off(x, z);
            let side = smoothstep(90., 55., off);
            if side <= 0. {
                continue;
            }
            let steep = f64::from(hypotf(
                bed[k + 2] - bed[k - 2],
                bed[k + 2 * n] - bed[k - 2 * n],
            ));
            let gentle = smoothstep(0.95, 0.6, steep / 8.);
            // The opening of a drop stays as even as its run made it.
            let start = starts.iter().map(|s| s.distance(DVec2::new(x, z)));
            let opening = smoothstep(480., 400., start.fold(f64::MAX, f64::min));
            let beside = smoothstep(lerp(8., 24., opening), lerp(20., 40., opening), off);
            let share = lerp(UNDERFOOT * (1. - opening), 1. - 0.5 * opening, beside);
            let (a, b) = (0.43 * x - 0.9 * z, -0.9 * x - 0.43 * z);
            let warp = 9. * noise(seed ^ 61, x / 47., z / 47.);
            let t = (b + warp) / 23. + 0.9 * noise(seed ^ 62, a / 60., b / 70.);
            let t = t - t.floor();
            // A long climb and a short fall.
            let wave = smoothstep(0., 0.72, t) * smoothstep(1., 0.7, t);
            let patch = smoothstep(-0.5, 0.3, noise(seed ^ 63, a / 38., b / 60.));
            let near = crate::weights(x, z, 4., m);
            let wild: f64 = near.iter().map(|&(k, w)| f64::from(wild[k]) * w).sum();
            let part = share * side * gentle * patch * wild * lines.free(x, z);
            land.h[k] += (height * part * (wave - 0.4)) as f32;
            if part > 0.15 {
                land.keep(k);
            }
        }
    }
}

#[test]
fn junction_eases_a_bank_without_flattening_a_plane_or_changing_the_surrounds() {
    let n = 25;
    let plane: Vec<_> = (0..n * n)
        .map(|i| (100 + n - i / n + i % n) as f32)
        .collect();
    let mut h = plane.clone();
    let ease = |h: &mut [f32]| {
        Snowscape {
            h,
            n,
            mask: &mut [],
        }
        .junction(DVec2::splat(24.), 18.);
    };
    ease(&mut h);
    assert_eq!(h, plane);
    let mid = 12 * n + 12;
    h[mid] += 8.;
    ease(&mut h);
    assert!(h[mid] > plane[mid] && h[mid] < plane[mid] + 2.);
    assert!(h[mid + 1] > plane[mid + 1]);
    assert_eq!(h[mid + 1] - plane[mid + 1], h[mid - 1] - plane[mid - 1]);
    for (i, &v) in h.iter().enumerate() {
        let p = DVec2::new((i % n) as f64, (i / n) as f64);
        if p.distance_squared(DVec2::splat(12.)) >= 9. * 9. {
            assert_eq!(v, plane[i]);
        }
    }
}
