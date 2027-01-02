use crate::{
    Mountain, Mountainside, World,
    generate::{BUILT, CARVED, GROOM},
    sample::Sample,
    weights,
};
use firn_sim::{
    math::{TAU, atan2, cos, sin, smoothstep},
    snow::{ContactProfile, SnowColumn, SnowPreset, SnowTuning, SurfaceKind},
    terrain::SiteParams,
    weather::{self, WeatherPreset},
};
use glam::DVec2;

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
    pub(super) deck: ContactProfile,
    /// Nodes along each side, 4 m apart.
    side: usize,
    nodes: Vec<Node>,
    profiles: Vec<ContactProfile>,
    lookup: Vec<usize>,
    archetypes: usize,
}
impl Snow {
    pub fn bare(side: usize, tuning: &SnowTuning) -> Self {
        Self {
            side,
            deck: ContactProfile::from_column(&SnowPreset::FirmGroomed.column(0.14), tuning),
            nodes: vec![Node::default(); side * side],
            profiles: vec![ContactProfile::from_column(
                &SnowColumn::default(),
                &SnowTuning::default(),
            )],
            lookup: vec![0],
            archetypes: 0,
        }
    }
    pub fn parts(&self, x: f64, z: f64) -> [(&ContactProfile, f64); 4] {
        weights(x, z, 4., self.side)
            .map(|(k, w)| (&self.profiles[self.lookup[self.nodes[k].key()]], w))
    }

    /// Worked snow occupies sites after the weather bins. Laying it on
    /// the same grid blends both appearance and edge hold at the margins.
    /// Equal depths avoid a step where two patches meet.
    fn lay_patches(&mut self, mountain: &Mountain, tuning: &SnowTuning) {
        for &(spot, along, across, pack) in &mountain.scenery.patches {
            let node = Node {
                id: (COUNT + pack as usize) as u16,
                scale: 16,
                flags: GROOM,
            };
            let key = node.key();
            if self.lookup[key] == 0 {
                self.lookup[key] = self.profiles.len();
                self.profiles
                    .push(ContactProfile::from_column(&pack.column(1.2), tuning));
            }
            let (at, down) = spot.find(mountain);
            let reach = along.max(across);
            let posts = |c: f64| {
                ((c - reach) / 4.).ceil() as usize
                    ..=(((c + reach) / 4.) as usize).min(self.side - 1)
            };
            for j in posts(at.y) {
                for i in posts(at.x) {
                    let p = DVec2::new(i as f64 * 4., j as f64 * 4.) - at;
                    if (p.dot(down) / along).powi(2) + (p.perp_dot(down) / across).powi(2) <= 1. {
                        self.nodes[j * self.side + i] = node;
                    }
                }
            }
        }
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

/// A groomer redistributes the new snow on a landing. Smooth only the
/// depth, leaving the cut of the jump and the underlying grade intact.
fn grade_landings(side: &Mountainside, relief: &mut [(f32, f32)]) {
    // Sample every four metres, tapering to the surrounding cover
    // across the outer part of the lane.
    const RADIUS: i32 = 4;
    let mountain = &side.mountain;
    let m = side.m();
    for jump in mountain.jumps() {
        let Some(entry) = mountain.drops[jump.line]
            .entry
            .as_ref()
            .filter(|e| e.groomed)
        else {
            continue;
        };
        let ((x, z), (dx, dz)) = mountain.lip(jump);
        let reach = 5. * jump.ramp;
        let radius = reach + entry.width;
        let range = |at: f64| {
            ((at - radius) * 0.25) as usize..=(((at + radius) * 0.25) as usize).min(m - 1)
        };
        let mut changes = Vec::new();
        for j in range(z) {
            for i in range(x) {
                let a = i as f64 * 4. - x;
                let b = j as f64 * 4. - z;
                let along = a * dx + b * dz;
                let cross = (a * dz - b * dx).abs();
                if !(jump.ramp..reach).contains(&along) || cross >= entry.width {
                    continue;
                }
                let share = smoothstep(jump.ramp, 1.5 * jump.ramp, along)
                    * smoothstep(reach, reach - jump.ramp, along)
                    * smoothstep(entry.width, 0.55 * entry.width, cross);
                let mut depth = 0.;
                let mut total = 0.;
                for n in -RADIUS..=RADIUS {
                    let w = (RADIUS + 1 - n.abs()) as f32;
                    let offset = f64::from(n) * 4.;
                    for (index, mix) in weights(
                        i as f64 * 4. + dx * offset,
                        j as f64 * 4. + dz * offset,
                        4.,
                        m,
                    ) {
                        depth += relief[index].0 * (mix as f32 * w);
                    }
                    total += w;
                }
                let k = j * m + i;
                changes.push((k, (depth / total - relief[k].0) * share as f32));
            }
        }
        for (k, change) in changes {
            relief[k].0 += change;
        }
    }
}

/// Lays the snow over the ground. Wind and sluffs carry it into the hollows, so
/// a deep pack hides bumps that a thin one still shows. Built jumps and wind drifts
/// keep their shape.
fn settle(grid: &mut [Sample], side: &Mountainside, relief: &[(f32, f32)]) {
    let (n, m) = (side.n(), side.m());
    let (ground, mask) = (&side.ground, &side.mask);
    let mut cover = Vec::with_capacity(grid.len());
    for (k, p) in grid.iter_mut().enumerate() {
        let mut depth = 0.;
        let mut amplitude = 0.;
        let mut loose = 0.;
        for (i, w) in weights((k % n * 2) as f64, (k / n * 2) as f64, 4., m) {
            depth += relief[i].0 * w as f32;
            amplitude += relief[i].1 * w as f32;
            loose += f32::from(mask[i] & (BUILT | CARVED) == 0) * w as f32;
        }
        p.y = ground[k] + depth;
        p.amplitude = amplitude;
        cover.push((depth / FILL_DEPTH).min(1.) * loose);
    }
    let mut from: Vec<f32> = grid.iter().map(|p| p.y).collect();
    let mut to = from.clone();
    for _ in 0..FILL_PASSES {
        for along in [1, n] {
            for j in 1..n - 1 {
                for k in j * n + 1..j * n + n - 1 {
                    let mean = 0.25 * (from[k - along] + from[k + along]) + 0.5 * from[k];
                    to[k] = from[k] + cover[k] * (mean - from[k]);
                }
            }
            std::mem::swap(&mut from, &mut to);
        }
    }
    for ((p, y), &g) in grid.iter_mut().zip(from).zip(ground.iter()) {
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
    /// Fills the short catch on the first Big Air landing. The stored ground, the
    /// weather and the lip stay as they are. Call it once on freshly laid snow.
    pub(super) fn grade_landing(&mut self) {
        // Tests also build small hills under this name, which lack the jump.
        if self.mountain().id != crate::HOME || self.mountain().size != 5376 {
            return;
        }
        // Metres from the start at (3192, 3740) and rise over the entry
        // profile. Only add fill between the two zeroes at 128 and 154.
        const FILL: &[(f64, f64)] = &[
            (120., 0.),
            (128., 0.),
            (136., 0.95),
            (148., 0.8),
            (154., 0.),
            (164., 0.),
        ];
        let n = self.side.n();
        for along in (130..154).step_by(2) {
            let rise = crate::generate::curve(FILL, along as f64, false);
            for x in (3174..3212).step_by(2) {
                let weight = smoothstep(20., 8., (x as f64 - 3192.).abs());
                let k = (3740 + along) / 2 * n + x / 2;
                let y = &mut self.grid[k].y;
                *y = (f64::from(*y) + rise * weight) as f32;
            }
        }
    }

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
        let mut found = self.find_sites(preset, tuning);
        schedule(&mut found.jobs, &self.local(preset), tuning, workers);
        self.lay(found);
    }

    /// The weather with bearings counted from where this place has its north.
    /// The sun of the weather then stands where the place says it does.
    fn local(&self, preset: &WeatherPreset) -> WeatherPreset {
        let mut local = preset.clone();
        for h in &mut local.hours {
            h.wind_from -= self.mountain().sun.to_radians();
        }
        local
    }

    /// Sorts the ground into kinds of site that get the same snow.
    fn find_sites(&self, preset: &WeatherPreset, tuning: &SnowTuning) -> Sites {
        let (n, m) = (self.side.n(), self.side.m());
        let sun = self.mountain().sun.to_radians();
        let lift = self.mountain().lift();
        let mut snow = Snow::bare(m, tuning);
        snow.lookup = vec![0; (COUNT + SnowPreset::ALL.len()) * 2 * SCALES];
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
        for (k, land) in self.land.iter().enumerate() {
            let elevation = self.side.ground[k / m * 2 * n + k % m * 2];
            let e = (((elevation - low) / band) as usize).min(7);
            let a = (land.aspect as f64 * 8. / TAU).round() as usize % 8;
            let slope = land.slope.to_degrees();
            let s = [15., 30., 45.].partition_point(|&v| slope >= v);
            let wind = land.exposure[dir] as f64 / 127.;
            let w = usize::from(wind > -0.32) + usize::from(wind > 0.32);
            let c = usize::from(land.tree_density > 0.32);
            let id = (((e * 8 + a) * 4 + s) * 3 + w) * 2 + c;
            let groom = self.side.mask[k] & GROOM;
            // Sixteenths keep a compact lookup while changing the actual
            // layer thicknesses (and thus the pressure tables) on thin snow.
            let fill = if groom != 0 {
                1.
            } else {
                1. + (land.curvature * 0.95).clamp(-0.25, 0.25)
            };
            let scale = (16. * fill * (1. - land.rock)).round() as u8;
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
                    elevation: low as f64 + band as f64 * (e as f64 + 0.5) - lift,
                    aspect: a as f64 * TAU / 8. - sun,
                    slope: [7.5_f64, 22.5, 37.5, 50.][s].to_radians(),
                    exposure: (w as f64 - 1.) * 0.7,
                    canopy: c as f64 * 0.7,
                });
            }
        }
        snow.lay_patches(self.mountain(), tuning);
        Sites { snow, jobs, dir }
    }

    /// Lays the solved snow over the ground.
    fn lay(&mut self, sites: Sites) {
        let Sites {
            mut snow,
            jobs,
            dir,
        } = sites;
        for (id, job) in jobs.into_iter().enumerate() {
            snow.archetypes += usize::from(job.site.is_some());
            for (key, profile) in job.profiles {
                snow.lookup[id * 2 * SCALES + key] = snow.profiles.len();
                snow.profiles.push(profile);
            }
        }
        let mut relief = Vec::with_capacity(snow.nodes.len());
        let m = self.side.m();
        let shapes = &self.side.mountain.curved.list;
        for (k, (node, land)) in snow.nodes.iter().zip(&self.land).enumerate() {
            let wind = land.exposure[dir] as f64 / 127.;
            let groom = node.flags & GROOM;
            let p = &snow.profiles[snow.lookup[node.key()]];
            let ripple = if p.depth <= 0. {
                0.
            } else if groom != 0 {
                0.00045
            } else {
                0.003
                    + (0.002 + 0.011 * p.surface.weight(SurfaceKind::WindPack))
                        * wind.max(0.) as f32
            };
            // Pipes are cut out of the snow and not buried in it.
            let (x, z) = ((k % m) as f64 * 4., (k / m) as f64 * 4.);
            let bare = self.side.ground[k / m * 2 * self.side.n() + k % m * 2];
            let beds = shapes.iter().filter_map(|s| s.bed(x, z, bare as f64));
            let open = beds.map(|b| b.1 as f32).fold(1., f32::min);
            relief.push((p.depth as f32 * open, ripple * open))
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.mountain().id == crate::horseshoe::ID {
            crate::horseshoe::blend_pack(m, &mut relief);
        }
        grade_landings(&self.side, &mut relief);
        settle(&mut self.grid, &self.side, &relief);
        self.lakes.melt(&self.side, &mut self.grid);
        self.snow = snow;
        self.settle();
        self.grade_landing();
    }

    /// Starts an incremental weather bake that yields bit-for-bit identical snow
    /// to [`Self::apply_conditions`], designed to run across frames on single-threaded
    /// targets such as `wasm32` without freezing the browser tab.
    pub fn begin_conditions(self, preset: WeatherPreset, tuning: SnowTuning) -> WeatherBake {
        let sites = self.find_sites(&preset, &tuning);
        let occupied = sites.jobs.iter().filter(|j| j.site.is_some()).count();
        WeatherBake {
            preset: self.local(&preset),
            world: self,
            tuning,
            sites,
            cursor: 0,
            solved: 0,
            total_occupied: occupied.max(1),
        }
    }
}

/// Every kind of site on a mountain and which ground is which.
struct Sites {
    snow: Snow,
    jobs: Vec<Job>,
    /// Direction the wind came from, in eighths.
    dir: usize,
}

/// Incremental snowpack baker created by [`World::begin_conditions`].
pub struct WeatherBake {
    world: World,
    preset: WeatherPreset,
    tuning: SnowTuning,
    sites: Sites,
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
        let jobs = &mut self.sites.jobs;
        let mut done_now = 0usize;
        while self.cursor < jobs.len() && done_now < max_archetypes.max(1) {
            let idx = self.cursor;
            self.cursor += 1;
            if jobs[idx].site.is_some() {
                solve(&mut jobs[idx..=idx], &self.preset, &self.tuning);
                self.solved += 1;
                done_now += 1;
            }
        }
        self.cursor >= jobs.len()
    }

    /// Commits the solved profiles to the [`World`] and updates its height grid
    /// and drop points.
    pub fn finish(mut self) -> World {
        while !self.step(64) {}
        self.world.lay(self.sites);
        self.world
    }
}
