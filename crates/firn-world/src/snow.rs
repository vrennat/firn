use crate::{
    M, N, World,
    generate::{BUILT, GROOM},
    sample::Sample,
    weights,
};
use firn_sim::{
    math::{TAU, atan2, cos, sin},
    snow::{ContactProfile, SnowColumn, SnowTuning, SurfaceKind},
    terrain::SiteParams,
    weather::{self, WeatherPreset},
};
const COUNT: usize = 8 * 8 * 4 * 3 * 2;
const SCALES: usize = 21;
const ROCK: u8 = 8;

#[derive(Default, Clone, Copy, PartialEq)]
struct Node {
    id: u16,
    scale: u8,
    flags: u8,
}
impl Node {
    fn key(self) -> usize {
        (self.id as usize * 2 + (self.flags & GROOM) as usize) * SCALES + self.scale as usize
    }
}
#[derive(PartialEq)]
pub(crate) struct Snow {
    nodes: Vec<Node>,
    profiles: Vec<ContactProfile>,
    lookup: Vec<usize>,
    archetypes: usize,
}
impl Snow {
    pub fn bare() -> Self {
        Self {
            nodes: vec![Node::default(); M * M],
            profiles: vec![ContactProfile::from_column(
                &SnowColumn::default(),
                &SnowTuning::default(),
            )],
            lookup: vec![0],
            archetypes: 0,
        }
    }
    pub fn parts(&self, x: f64, z: f64) -> [(&ContactProfile, f64); 4] {
        weights(x, z, 4., M).map(|(k, w)| (&self.profiles[self.lookup[self.nodes[k].key()]], w))
    }
}
// Discover all occupied scales before running weather. Each job has exclusive
// output storage. Reduce in bin order, independent of thread scheduling.
#[derive(Default)]
struct Job {
    site: Option<SiteParams>,
    scales: [u32; 2],
    profiles: Vec<(usize, ContactProfile)>,
}

fn solve(jobs: &mut [Job], preset: &WeatherPreset, tuning: &SnowTuning) {
    for job in jobs {
        let Some(site) = job.site else { continue };
        let column = weather::build_column(preset, &site).0;
        for (groom, scales) in job.scales.into_iter().enumerate() {
            if scales == 0 {
                continue;
            }
            let groomed;
            let source = if groom == 1 {
                groomed = weather::groom(&column, preset);
                &groomed
            } else {
                &column
            };
            for scale in 1..SCALES {
                if scales & (1 << scale) == 0 {
                    continue;
                }
                let mut pack = source.clone();
                for layer in &mut pack.layers {
                    layer.mass *= scale as f64 / 16.
                }
                job.profiles.push((
                    groom * SCALES + scale,
                    ContactProfile::from_column(&pack, tuning),
                ))
            }
        }
    }
}

fn schedule(jobs: &mut [Job], preset: &WeatherPreset, tuning: &SnowTuning, workers: usize) {
    #[cfg(not(target_arch = "wasm32"))]
    if workers > 1 {
        let size = jobs.len().div_ceil(workers);
        std::thread::scope(|scope| {
            for chunk in jobs.chunks_mut(size) {
                scope.spawn(move || solve(chunk, preset, tuning));
            }
        });
        return;
    }
    #[cfg(target_arch = "wasm32")]
    let _ = workers;
    solve(jobs, preset, tuning)
}

/// Lays the snow over the ground. Wind and sluffs carry it into the hollows, so
/// a deep pack hides bumps that a thin one still shows. Built jumps keep their shape.
fn settle(grid: &mut [Sample], ground: &[f32], relief: &[(f32, f32)], mask: &[u8]) {
    let mut cover = Vec::with_capacity(grid.len());
    for (k, p) in grid.iter_mut().enumerate() {
        let mut depth = 0.;
        let mut amplitude = 0.;
        let mut loose = 0.;
        for (i, w) in weights((k % N * 2) as f64, (k / N * 2) as f64, 4., M) {
            depth += relief[i].0 * w as f32;
            amplitude += relief[i].1 * w as f32;
            loose += f32::from(mask[i] & BUILT == 0) * w as f32;
        }
        p.y = ground[k] + depth;
        p.amplitude = amplitude;
        cover.push((depth / FILL_DEPTH).min(1.) * loose);
    }
    let mut from: Vec<f32> = grid.iter().map(|p| p.y).collect();
    let mut to = from.clone();
    for _ in 0..FILL_PASSES {
        for along in [1, N] {
            for j in 1..N - 1 {
                for k in j * N + 1..j * N + N - 1 {
                    let mean = 0.25 * (from[k - along] + from[k + along]) + 0.5 * from[k];
                    to[k] = from[k] + cover[k] * (mean - from[k]);
                }
            }
            std::mem::swap(&mut from, &mut to);
        }
    }
    for ((p, y), &g) in grid.iter_mut().zip(from).zip(ground) {
        p.y = y.max(g);
    }
}

/// Snow this deep moves freely enough to fill the ground's small hollows.
const FILL_DEPTH: f32 = 0.8;
/// Rounds of smoothing on the 2 m grid. Eight blur over about 4 m, which hides
/// bumps the size of a ski and keeps rolls the size of a turn. The ground itself
/// is fitted to surveys of bare summer slopes.
const FILL_PASSES: usize = 8;

impl World {
    pub fn archetype_count(&self) -> usize {
        self.snow.archetypes
    }
    pub fn apply_conditions(&mut self, preset: &WeatherPreset, tuning: &SnowTuning) {
        #[cfg(not(target_arch = "wasm32"))]
        let workers = std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(6);
        #[cfg(target_arch = "wasm32")]
        let workers = 1;
        self.apply_with_workers(preset, tuning, workers)
    }
    pub(super) fn apply_with_workers(
        &mut self,
        preset: &WeatherPreset,
        tuning: &SnowTuning,
        workers: usize,
    ) {
        let mut snow = Snow::bare();
        snow.lookup = vec![0; COUNT * 2 * SCALES];
        let (mut east, mut north) = (0., 0.);
        for h in &preset.hours {
            east += sin(h.wind_from) * h.wind;
            north += cos(h.wind_from) * h.wind;
        }
        let dir = ((atan2(east, north).rem_euclid(TAU) * 8. / TAU).round() as usize) % 8;
        let (mut low, mut high) = (f32::MAX, f32::MIN);
        for &y in self.ground() {
            low = low.min(y);
            high = high.max(y)
        }
        let band = ((high - low) / 8.).max(0.01);
        let mut jobs: Vec<Job> = (0..COUNT).map(|_| Job::default()).collect();
        let mut relief = Vec::with_capacity(M * M);
        for (k, m) in self.land.iter().enumerate() {
            let elevation = self.side.ground[k / M * 2 * N + k % M * 2];
            let e = (((elevation - low) / band) as usize).min(7);
            let a = (m.aspect as f64 * 8. / TAU).round() as usize % 8;
            let slope = m.slope.to_degrees();
            let s = [15., 30., 45.].partition_point(|&v| slope >= v);
            let wind = m.exposure[dir] as f64 / 127.;
            let w = usize::from(wind > -0.32) + usize::from(wind > 0.32);
            let c = usize::from(m.tree_density > 0.32);
            let id = (((e * 8 + a) * 4 + s) * 3 + w) * 2 + c;
            let groom = self.side.mask[k] & GROOM;
            // Sixteenths keep a compact lookup while changing the actual
            // layer thicknesses (and thus the pressure tables) on thin snow.
            let fill = if groom != 0 {
                1.
            } else {
                1. + (m.curvature * 0.95).clamp(-0.25, 0.25)
            };
            let scale = (16. * fill * (1. - m.rock)).round() as u8;
            let node = Node {
                id: id as u16,
                scale,
                flags: if scale == 0 { ROCK } else { groom },
            };
            snow.nodes[k] = node;
            if scale > 0 {
                let job = &mut jobs[id];
                job.scales[groom as usize] |= 1 << scale;
                job.site.get_or_insert_with(|| SiteParams {
                    elevation: low as f64 + band as f64 * (e as f64 + 0.5),
                    aspect: a as f64 * TAU / 8.,
                    slope: [7.5_f64, 22.5, 37.5, 50.][s].to_radians(),
                    exposure: (w as f64 - 1.) * 0.7,
                    canopy: c as f64 * 0.7,
                });
            }
        }
        schedule(&mut jobs, preset, tuning, workers);
        for (id, job) in jobs.into_iter().enumerate() {
            snow.archetypes += usize::from(job.site.is_some());
            for (key, profile) in job.profiles {
                snow.lookup[id * 2 * SCALES + key] = snow.profiles.len();
                snow.profiles.push(profile);
            }
        }
        for (k, node) in snow.nodes.iter().enumerate() {
            let key = node.key();
            let wind = self.land[k].exposure[dir] as f64 / 127.;
            let groom = node.flags & GROOM;
            let p = &snow.profiles[snow.lookup[key]];
            let ripple = if p.depth <= 0. {
                0.
            } else if groom != 0 {
                0.00045
            } else {
                0.003
                    + (0.002 + 0.011 * p.surface.weight(SurfaceKind::WindPack))
                        * wind.max(0.) as f32
            };
            relief.push((p.depth as f32, ripple))
        }
        settle(&mut self.grid, &self.side.ground, &relief, &self.side.mask);
        self.snow = snow;
        self.update_drops()
    }

    /// Starts an incremental weather bake that yields bit-for-bit identical snow
    /// to [`Self::apply_conditions`], designed to run across frames on single-threaded
    /// targets such as `wasm32` without freezing the browser tab.
    pub fn begin_conditions(self, preset: WeatherPreset, tuning: SnowTuning) -> WeatherBake {
        let mut snow = Snow::bare();
        snow.lookup = vec![0; COUNT * 2 * SCALES];
        let (mut east, mut north) = (0., 0.);
        for h in &preset.hours {
            east += sin(h.wind_from) * h.wind;
            north += cos(h.wind_from) * h.wind;
        }
        let dir = ((atan2(east, north).rem_euclid(TAU) * 8. / TAU).round() as usize) % 8;
        let (mut low, mut high) = (f32::MAX, f32::MIN);
        for &y in self.ground() {
            low = low.min(y);
            high = high.max(y)
        }
        let band = ((high - low) / 8.).max(0.01);
        let mut jobs: Vec<Job> = (0..COUNT).map(|_| Job::default()).collect();
        for (k, m) in self.land.iter().enumerate() {
            let elevation = self.side.ground[k / M * 2 * N + k % M * 2];
            let e = (((elevation - low) / band) as usize).min(7);
            let a = (m.aspect as f64 * 8. / TAU).round() as usize % 8;
            let slope = m.slope.to_degrees();
            let s = [15., 30., 45.].partition_point(|&v| slope >= v);
            let wind = m.exposure[dir] as f64 / 127.;
            let w = usize::from(wind > -0.32) + usize::from(wind > 0.32);
            let c = usize::from(m.tree_density > 0.32);
            let id = (((e * 8 + a) * 4 + s) * 3 + w) * 2 + c;
            let groom = self.side.mask[k] & GROOM;
            let fill = if groom != 0 {
                1.
            } else {
                1. + (m.curvature * 0.95).clamp(-0.25, 0.25)
            };
            let scale = (16. * fill * (1. - m.rock)).round() as u8;
            let node = Node {
                id: id as u16,
                scale,
                flags: if scale == 0 { ROCK } else { groom },
            };
            snow.nodes[k] = node;
            if scale > 0 {
                let job = &mut jobs[id];
                job.scales[groom as usize] |= 1 << scale;
                job.site.get_or_insert_with(|| SiteParams {
                    elevation: low as f64 + band as f64 * (e as f64 + 0.5),
                    aspect: a as f64 * TAU / 8.,
                    slope: [7.5_f64, 22.5, 37.5, 50.][s].to_radians(),
                    exposure: (w as f64 - 1.) * 0.7,
                    canopy: c as f64 * 0.7,
                });
            }
        }
        let total_occupied = jobs.iter().filter(|j| j.site.is_some()).count().max(1);
        WeatherBake {
            world: self,
            preset,
            tuning,
            snow,
            jobs,
            dir,
            cursor: 0,
            solved: 0,
            total_occupied,
        }
    }
}

/// Incremental snowpack baker created by [`World::begin_conditions`].
pub struct WeatherBake {
    world: World,
    preset: WeatherPreset,
    tuning: SnowTuning,
    snow: Snow,
    jobs: Vec<Job>,
    dir: usize,
    cursor: usize,
    solved: usize,
    total_occupied: usize,
}

impl WeatherBake {
    /// Fraction of occupied weather archetypes solved so far (`0.0..=1.0`).
    pub fn progress(&self) -> f32 {
        (self.solved as f32 / self.total_occupied as f32).clamp(0.0, 1.0)
    }

    /// Solves up to `max_archetypes` occupied archetypes. Returns `true` once all
    /// archetypes are solved and [`Self::finish`] can be called.
    pub fn step(&mut self, max_archetypes: usize) -> bool {
        let mut done_now = 0usize;
        while self.cursor < self.jobs.len() && done_now < max_archetypes.max(1) {
            let idx = self.cursor;
            self.cursor += 1;
            if self.jobs[idx].site.is_some() {
                solve(&mut self.jobs[idx..=idx], &self.preset, &self.tuning);
                self.solved += 1;
                done_now += 1;
            }
        }
        self.cursor >= self.jobs.len()
    }

    /// Commits the solved profiles to the [`World`] and updates its height grid
    /// and drop points.
    pub fn finish(mut self) -> World {
        while self.cursor < self.jobs.len() {
            self.step(64);
        }
        for (id, job) in self.jobs.into_iter().enumerate() {
            self.snow.archetypes += usize::from(job.site.is_some());
            for (key, profile) in job.profiles {
                self.snow.lookup[id * 2 * SCALES + key] = self.snow.profiles.len();
                self.snow.profiles.push(profile);
            }
        }
        let mut relief = Vec::with_capacity(M * M);
        for (k, node) in self.snow.nodes.iter().enumerate() {
            let key = node.key();
            let wind = self.world.land[k].exposure[self.dir] as f64 / 127.;
            let groom = node.flags & GROOM;
            let p = &self.snow.profiles[self.snow.lookup[key]];
            let ripple = if p.depth <= 0. {
                0.
            } else if groom != 0 {
                0.00045
            } else {
                0.003
                    + (0.002 + 0.011 * p.surface.weight(SurfaceKind::WindPack))
                        * wind.max(0.) as f32
            };
            relief.push((p.depth as f32, ripple))
        }
        let side = &self.world.side;
        settle(&mut self.world.grid, &side.ground, &relief, &side.mask);
        self.world.snow = self.snow;
        self.world.update_drops();
        self.world
    }
}
