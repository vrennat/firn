//! Motion of the visible skin after a ski leaves. The simulation's pressure,
//! transport ledger and replay data stay untouched. Work from the original
//! profile and elapsed time, never from the previous picture.

use super::{ALL, Area, TILE, both};
use firn_sim::{
    math::smoothstep,
    sim::Setup,
    snow::{CELL, SkiMark, TILE_CELLS},
    terrain::Terrain,
};
use glam::{DVec2, IVec2, Vec2, Vec3Swizzles};
use std::collections::{HashMap, VecDeque};

/// Only recent marks can still be moving when seeking into a long replay.
#[derive(Default)]
pub(crate) struct PrintTimes(VecDeque<f32>);

impl PrintTimes {
    /// Long replay seeks retain timestamps for just the newest marks.
    pub fn timed<'a>(&'a self, marks: &'a [SkiMark]) -> impl Iterator<Item = (&'a SkiMark, f32)> {
        marks.iter().rev().zip(self.0.iter().rev().copied()).rev()
    }

    /// Append only the slices made since the previous tick. A reset
    /// discards the previous stamps with the corresponding marks.
    pub fn tick(&mut self, count: usize, time: f64) {
        if count < self.0.len() {
            self.0.clear();
        }
        self.0.resize(count, time as f32);
    }

    pub fn push(&mut self, time: f64) {
        if self.0.len() == 16_384 {
            self.0.pop_front();
        }
        self.0.push_back(time as f32);
    }
}

/// Wind-blown and falling powder since a mark, in the same units as
/// Setup::weather_rate. Integrate in fixed four-second intervals so a scrub
/// doesn't skip the peak of a squall or heal the cut when a lull arrives.
#[derive(Clone, Copy, Default)]
pub(crate) struct Storm {
    pub wind: Vec2,
    pub blowing: f32,
    pub rate: f32,
    start: f32,
    now: f32,
    total: [f32; 32],
}

impl Storm {
    pub(crate) fn new(setup: Setup, time: f32) -> Self {
        let wind = setup.wind.xz().as_vec2();
        let mut out = Self {
            wind: wind.normalize_or_zero(),
            blowing: smoothstep(2., 15., setup.wind.length()) as f32,
            rate: setup.weather_rate() as f32,
            now: time,
            start: (time / 4.).floor() * 4. - 120.,
            ..Default::default()
        };
        if out.rate > 0. && setup.sky.change > 0. {
            for i in 1..out.total.len() {
                let t = f64::from(out.start) + 4. * i as f64 - 2.;
                let snow = setup.weather(t).snow;
                let blown = setup.wind.length() * setup.air().swell(t);
                let rate = 0.012 * snow + 0.009 * smoothstep(2., 15., blown);
                out.total[i] = out.total[i - 1] + 4. * (rate as f32 - out.rate);
            }
        }
        out
    }

    pub fn cover(&self, weather: f32) -> f32 {
        if weather <= 0. || self.rate == 0. {
            return 0.;
        }
        let anomaly = |time: f32| {
            let q = ((time - self.start) * 0.25).clamp(0., 31.);
            let i = (q as usize).min(30);
            self.total[i] + (q - i as f32) * (self.total[i + 1] - self.total[i])
        };
        (weather + anomaly(self.now) - anomaly(self.now - weather / self.rate)).max(0.)
    }
}

/// Remember age and snow hardness at 20 cm, while the cut itself stays
/// at 5 cm. A stamp lies on both of its lips. At most 8 MiB of timestamps.
const SIDE: i32 = TILE_CELLS as i32;
const STEP: i32 = 4;
const GRID: i32 = SIDE / STEP;
const SLOTS: usize = (GRID * GRID) as usize;
const KEEP: usize = 2_560;
const REST: f32 = 1.1;
/// Steps of the collapse in a second.
const RATE: f32 = 25.;

#[derive(Clone, Copy, Default)]
struct Stamp {
    time: f32,
    weather: f32,
    soft: f32,
}

struct Patch {
    stamps: Box<[Stamp; SLOTS]>,
    slope: Vec2,
}

#[derive(Default)]
pub(super) struct Powder {
    patches: HashMap<IVec2, Patch>,
    order: VecDeque<IVec2>,
    active: HashMap<IVec2, (Area, f32)>,
    pub dirty: Vec<(IVec2, Area)>,
    /// Tiles that the latest step changed and that still wait for their frame, and how
    /// many there were.
    waiting: VecDeque<(IVec2, Area)>,
    due: usize,
    pub storm: Storm,
    forecast: Option<Setup>,
    time: f32,
    settle: bool,
}

fn index(p: IVec2) -> (IVec2, usize) {
    let key = p.div_euclid(IVec2::splat(SIDE));
    let spot = (p - key * SIDE) / STEP;
    (key, (spot.x + spot.y * GRID) as usize)
}

impl Powder {
    pub fn advance(
        &mut self,
        marks: &[SkiMark],
        now: f32,
        weather: f32,
        setup: Setup,
        [settle, fill]: [bool; 2],
        times: PrintTimes,
    ) {
        let forecast = fill.then_some(setup);
        if forecast != self.forecast || (now / 4.).floor() != (self.storm.now / 4.).floor() {
            self.storm = forecast.map_or_else(Storm::default, |s| Storm::new(s, now));
            self.forecast = forecast;
        }
        self.storm.now = now;
        self.settle = settle;
        let previous = self.time;
        // A 40 ms increment is well below the shortest collapse. Do not
        // keep re-uploading the same snow while a replay is paused.
        self.time = (now * RATE).floor() / RATE;
        for (i, m) in marks.iter().enumerate() {
            if m.ski >= crate::poles::FIRST || m.depth[0].max(m.depth[1]) < 0.006 {
                continue;
            }
            let soft = 1. - smoothstep(0.14, 0.57, m.hardness.into()) as f32;
            if soft <= 0. || m.hardness <= 0. {
                continue;
            }
            let back = marks.len() - i - 1;
            let time = if times.0.is_empty() {
                now
            } else {
                times
                    .0
                    .len()
                    .checked_sub(back + 1)
                    .map_or(now - 2., |j| times.0[j])
            };
            let stamp = Stamp {
                time,
                weather: m.weather.min(weather),
                soft,
            };
            // A long wipe extends well past its middle.
            let length = f64::from(m.length);
            let n = (length / 0.15).ceil().clamp(1., 20.) as i32;
            for j in 0..n {
                let t = (f64::from(j) + 0.5) / f64::from(n) - 0.5;
                let at = m.position.xz() + m.along.xz() * (t * length);
                self.press(at, stamp);
            }
        }
        if previous != self.time {
            // What did not get its turn is drawn now, or again with this step.
            self.waiting.retain(|(k, _)| !self.active.contains_key(k));
            self.active.retain(|&k, &mut (area, until)| {
                self.waiting.push_back((k, area));
                self.time < until
            });
            self.due = self.waiting.len();
        }
        // All tiles of a step in one frame would make that frame late. Share them out over
        // the frames until shortly before the next step. After a jump nothing can wait.
        let on = self.time - previous;
        let share = if (0. ..1.5 / RATE).contains(&on) {
            ((now - self.time) * RATE / 0.75).clamp(0., 1.)
        } else {
            1.
        };
        let drawn = (self.due as f32 * share).ceil() as usize;
        while self.due - self.waiting.len() < drawn.max(1)
            && let Some((key, area)) = self.waiting.pop_front()
        {
            let grown = self.active.get(&key).map_or(area, |a| both(area, a.0));
            self.dirty.push((key, grown));
        }
    }

    fn press(&mut self, at: DVec2, stamp: Stamp) {
        let p = (at / CELL).floor().as_ivec2();
        for z in -1..=1 {
            for x in -1..=1 {
                let (key, i) = index(p + IVec2::new(x, z) * STEP);
                let patch = self.patches.entry(key).or_insert_with(|| {
                    self.order.push_back(key);
                    Patch {
                        stamps: Box::new([Stamp::default(); SLOTS]),
                        slope: Vec2::NAN,
                    }
                });
                patch.stamps[i] = stamp;
                if self.order.len() > KEEP {
                    let old = self.order.pop_front().unwrap();
                    self.patches.remove(&old);
                    self.active.remove(&old);
                }
                if self.settle && self.time < stamp.time + REST {
                    let lo = IVec2::new(i as i32 % GRID, i as i32 / GRID) * STEP;
                    let area = [(lo - 1).max(ALL[0]), (lo + STEP).min(ALL[1])];
                    let entry = self.active.entry(key).or_insert((area, stamp.time + REST));
                    entry.0 = both(entry.0, area);
                    entry.1 = entry.1.max(stamp.time + REST);
                }
            }
        }
    }

    pub fn slope(&mut self, hill: &dyn Terrain, key: IVec2) {
        if let Some(patch) = self.patches.get_mut(&key)
            && !patch.slope.is_finite()
        {
            let at = (key.as_dvec2() + 0.5) * TILE;
            let ground = hill.surface(at.x, at.y);
            patch.slope = Vec2::new(ground.dhdx as f32, ground.dhdz as f32);
        }
    }
}

// A pocket of cold powder gives way as one piece. Interpolate in world
// space so neither a tile seam nor a moving texture window can cut it off.
fn pocket(at: Vec2) -> f32 {
    let q = at * 0.23;
    let a = q.floor().as_ivec2();
    let f = q - q.floor();
    let w = f * f * (3. - 2. * f);
    let hash = |p: IVec2| {
        // Match scatter() in grooves.wgsl so the floor and the narrow
        // profile collect in the same places.
        let h = (p.x as u32).wrapping_mul(1_597_334_677) ^ (p.y as u32).wrapping_mul(3_812_015_801);
        let h = (h ^ (h >> 15)).wrapping_mul(2_246_822_519);
        ((h ^ (h >> 13)) & 0xffff) as f32 / 65535.
    };
    let row = |p| hash(p) * (1. - w.x) + hash(p + IVec2::X) * w.x;
    row(a) * (1. - w.y) + row(a + IVec2::Y) * w.y
}

impl Powder {
    /// The input includes one cell around the requested area on every side.
    /// Compute both ends of every transfer from the same unmodified surface.
    /// At a tile edge the other half is computed by the neighbouring tile.
    pub fn surface(
        &self,
        key: IVec2,
        [first, last]: Area,
        src: &[[f32; 2]],
        weather: f32,
    ) -> Vec<[f32; 2]> {
        let width = (last.x - first.x + 3) as usize;
        let height = |at: usize| src[at][1] - src[at][0];
        let mut out = Vec::with_capacity((width - 2) * (src.len() / width - 2));
        let patch = &self.patches[&key];
        for z in first.y..=last.y {
            for x in first.x..=last.x {
                let at = ((z - first.y + 1) as usize * width) + (x - first.x + 1) as usize;
                let p = IVec2::new(x, z) + key * SIDE;
                let stamp = patch.stamps[index(p).1];
                let mut cell = src[at];
                if stamp.soft > 0. {
                    let age = self.time - stamp.time;
                    let change = if self.settle && age > 0.10 {
                        self.collapse(p, at, width, &height, stamp, patch.slope)
                    } else {
                        0.
                    };
                    // A falling rim strips loose powder before exposing snow
                    // underneath. The same volume at its foot is loose again.
                    let loose = cell[1] + change;
                    cell[0] -= loose.min(0.);
                    cell[1] = loose.max(0.);
                    if self.storm.rate > 0. && weather > stamp.weather && cell[0] + cell[1] > 0. {
                        // A hollow just below the upwind wall catches more
                        // spindrift. Roughness is fixed to the mountain.
                        let grad = Vec2::new(
                            height(at + 1) - height(at - 1),
                            height(at + width) - height(at - width),
                        );
                        let shelter = (-grad.dot(self.storm.wind) * 19.).clamp(0., 1.);
                        let veil = 0.18 + 1.25 * pocket((p.as_vec2() + 0.5) * 0.5 + 31.);
                        let cover = self.storm.cover(weather - stamp.weather) * stamp.soft * veil;
                        let swept = self.storm.blowing * shelter;
                        cell[0] *= (-cover * (0.46 + 2.8 * swept)).exp();
                        cell[1] *= (-cover * (0.85 - 0.55 * swept)).exp();
                    }
                }
                out.push(cell);
            }
        }
        out
    }

    fn collapse(
        &self,
        p: IVec2,
        at: usize,
        width: usize,
        height: &impl Fn(usize) -> f32,
        stamp: Stamp,
        slope: Vec2,
    ) -> f32 {
        let mut gained = 0.;
        for (dir, next) in [
            (IVec2::X, at + 1),
            (-IVec2::X, at - 1),
            (IVec2::Y, at + width),
            (-IVec2::Y, at - width),
        ] {
            let here = height(at);
            let there = height(next);
            let step = there - here;
            let ridge = here.min(there);
            if step.abs() < 0.003 {
                continue;
            }
            let (b, grade) = if index(p) == index(p + dir) {
                (stamp, slope)
            } else {
                let (k, i) = index(p + dir);
                let Some(other) = self.patches.get(&k) else {
                    continue;
                };
                (other.stamps[i], (other.slope + slope) * 0.5)
            };
            let soft = stamp.soft.min(b.soft);
            if soft <= 0. || !grade.is_finite() {
                continue;
            }
            let age = self.time - stamp.time.max(b.time);
            let at_edge = p.as_vec2() + 0.5 * dir.as_vec2();
            let strength = pocket(at_edge);
            let delay = 0.10 + 0.37 * strength;
            let fallen = ((age - delay) / (REST - delay)).clamp(0., 1.);
            let fallen = fallen * fallen * (3. - 2. * fallen);
            if fallen == 0. {
                continue;
            }
            // A ski pushes a ribbon of loose powder out of the groove.
            // As it comes to rest, adjoining grains stick in little heaps.
            // Trade only snow above the original surface, never the packed
            // bed. The pair uses the younger stamp, even on a second lap.
            // Both ends see exactly opposite transfers, including at seams.
            if ridge > 0.003 {
                let held = |at: IVec2| pocket(at.as_vec2() * 3.23 + 19.);
                let share = (held(p) - held(p + dir)) * 0.21;
                let available = (ridge - 0.003).min(0.045);
                let level = (1. - step.abs() / 0.018).max(0.);
                gained += share * available * level * fallen * soft;
            }
            // A 5 cm step can hold an additional centimetre or two before
            // failing. Include the actual grade but never start a flow on
            // untouched ground or reverse a step on the uphill wall.
            let limit = (0.10 + 0.33 * strength + 0.6 * (1. - soft)) * CELL as f32;
            let drop = step.abs() + step.signum() * grade.dot(dir.as_vec2()) * CELL as f32;
            let spill = (drop - limit).clamp(0., step.abs());
            gained += step.signum() * 0.23 * spill * fallen * soft;
        }
        gained
    }

    pub fn moving(&self, key: IVec2) -> bool {
        self.active.contains_key(&key)
    }

    pub fn has(&self, key: IVec2) -> bool {
        self.patches.contains_key(&key) && (self.settle || self.storm.rate > 0.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec3;

    const RIM: [f32; 2] = [0., 0.025];
    const CUT: [f32; 2] = [0.085, 0.];

    fn ski(hardness: f32) -> SkiMark {
        SkiMark {
            position: DVec3::new(0., 0., 0.025),
            along: DVec3::Z,
            length: 1.5,
            hardness,
            depth: [0.085; 2],
            half_width: 0.055,
            ..Default::default()
        }
    }

    fn print(time: f32, marks: &[SkiMark], times: PrintTimes, slope: f32) -> Powder {
        let mut p = Powder::default();
        p.advance(marks, time, 0., Setup::default(), [true, false], times);
        for patch in p.patches.values_mut() {
            patch.slope = Vec2::X * slope;
        }
        p
    }

    // A straight bank exactly on the boundary between tiles -1 and 0.
    fn seam(p: &Powder, weather: f32, z: i32) -> [[f32; 2]; 2] {
        [-1, 0].map(|x| {
            let at = IVec2::new(x, z);
            let (key, _) = index(at);
            let raw = if x == -1 { RIM } else { CUT };
            if !p.has(key) {
                return raw;
            }
            let src = [RIM, raw, CUT].repeat(3);
            p.surface(key, [at - key * SIDE; 2], &src, weather)[0]
        })
    }

    fn after(slope: f32, time: f32, hardness: f32) -> [[f32; 2]; 2] {
        let mut times = PrintTimes::default();
        times.push(0.);
        let p = print(time, &[ski(hardness)], times, slope);
        seam(&p, 0., 0)
    }

    #[test]
    fn loose_rims_clump_without_widening_the_packed_lane_or_creating_snow() {
        let mound = |hardness, age| {
            let mut times = PrintTimes::default();
            times.push(0.);
            let powder = print(age, &[ski(hardness)], times, 0.);
            // A narrow raised bank along the tile boundary. Include its
            // whole support and both end caps in the volume measurement.
            let raw = |x: i32, z: i32| {
                if (-2..=1).contains(&x) && (-8..8).contains(&z) {
                    [0., if (x + z) & 1 == 0 { 0.023 } else { 0.027 }]
                } else {
                    [0., 0.]
                }
            };
            let mut sum = 0.;
            let mut low = 1.0_f32;
            let mut high = 0.0_f32;
            for z in -9..=8 {
                for x in -3..=2 {
                    let pos = IVec2::new(x, z);
                    let (key, _) = index(pos);
                    let src: Vec<_> = (-1..=1)
                        .flat_map(|j| (-1..=1).map(move |i| raw(x + i, z + j)))
                        .collect();
                    let at = if powder.has(key) {
                        powder.surface(key, [pos - key * SIDE; 2], &src, 0.)[0]
                    } else {
                        raw(x, z)
                    };
                    assert_eq!(at[0], 0.);
                    assert!(at[1] >= 0.);
                    sum += at[1];
                    if (-1..=0).contains(&x) && (-7..7).contains(&z) {
                        low = low.min(at[1]);
                        high = high.max(at[1]);
                    }
                }
            }
            assert!((sum - 64. * RIM[1]).abs() < 1e-5, "{sum}");
            (low, high)
        };
        assert_eq!(mound(0.7, 2.), (0.023, 0.027));
        assert_eq!(mound(0.08, 0.08), (0.023, 0.027));
        let (low, high) = mound(0.08, 2.);
        assert!(high > 0.027 && high - low > 0.006, "{low}..{high}");
        assert_eq!(mound(0.08, 5.), (low, high));
    }

    #[test]
    fn settling_waits_then_conserves_volume_across_a_tile_seam() {
        assert_eq!(after(0., 0.10, 0.08), [RIM, CUT]);
        let mut last = 0.;
        for frame in 3..=30 {
            let [rim, cut] = after(0., frame as f32 / 25., 0.08);
            let gained = cut[1];
            let lost = RIM[1] - (rim[1] - rim[0]);
            assert!((lost - gained).abs() < 1e-7 && gained >= last);
            last = gained;
        }
        assert!(last > 0.015);
        assert_eq!(after(0., 1.12, 0.08), after(0., 100., 0.08));
        assert!(after(0.5, 2., 0.08)[1][1] < after(-0.5, 2., 0.08)[1][1]);
        assert_eq!(after(0.5, 2., 0.72), [RIM, CUT]);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn skipping_draws_does_not_restart_a_collapse() {
        let mut ride = crate::ride::Ride::new(firn_sim::test_hill::Lane::Powder);
        for _ in 0..28 {
            ride.advance(0.05, Default::default());
        }
        let marks = ride.marks();
        let times = &ride.replay_prints.0;
        assert_eq!(times.len(), marks.len());
        assert!(times.back().unwrap() - times.front().unwrap() > REST);
        ride.advance(0., Default::default());
        assert!(ride.marks().is_empty());
        assert!(ride.replay_prints.0.is_empty());
    }

    #[test]
    fn a_seek_and_a_pause_reproduce_the_age_of_a_cut_even_in_still_air() {
        let mut p = print(0., &[ski(0.08)], Default::default(), 0.);
        for time in [0.17, 0.27, 0.55, 0.74] {
            p.advance(
                &[],
                time,
                0.,
                Setup::default(),
                [true, false],
                Default::default(),
            );
        }
        let result = seam(&p, 0., 0);
        assert_ne!(result, [RIM, CUT]);
        assert_eq!(result, after(0., 0.74, 0.08));
        p.dirty.clear();
        p.advance(
            &[],
            0.74,
            0.,
            Setup::default(),
            [true, false],
            Default::default(),
        );
        assert!(p.dirty.is_empty());
        assert_eq!(seam(&p, 0., 0), result);
        p.advance(
            &[],
            3.,
            0.,
            Setup::default(),
            [true, false],
            Default::default(),
        );
        assert!(!p.dirty.is_empty() && p.active.is_empty());
        assert_eq!(seam(&p, 0., 0), after(0., 3., 0.08));
    }

    #[test]
    fn blowing_snow_collects_in_lee_pockets_and_leaves_hard_tracks_alone() {
        let depth = |wind: f64, hardness, z| {
            let setup = Setup {
                wind: DVec3::X * wind,
                ..Default::default()
            };
            let mut p = Powder::default();
            p.advance(
                &[ski(hardness)],
                20.,
                0.18,
                setup,
                [false, true],
                Default::default(),
            );
            seam(&p, 0.18, z)[1][0]
        };
        let lee = depth(15., 0.08, 0);
        let exposed = depth(-15., 0.08, 0);
        assert!(lee < exposed && exposed < CUT[0]);
        assert_ne!(lee, depth(15., 0.08, 6));
        assert_eq!(depth(15., 0.70, 0), CUT[0]);
        assert_eq!(depth(0., 0.08, 0), CUT[0]);
    }

    #[test]
    fn filtering_the_animated_patch_matches_a_whole_tile_and_preserves_the_sim() {
        use super::super::Open;
        use firn_sim::snow::SnowTiles;
        let mut tiles = SnowTiles::new(4);
        for z in 0..36 {
            let y = (z as f64 + 0.5) * CELL;
            for x in -2..=1 {
                tiles.edit((x as f64 + 0.5) * CELL, y, |c| c.packed = 0.15);
            }
            tiles.edit(-2.5 * CELL, y, |c| c.loose = 0.03);
        }
        let before = tiles.clone();
        let mut p = print(0., &[ski(0.08)], PrintTimes::default(), 0.3);
        p.time = 2.;
        let mut open = Open {
            powder: Some(&p),
            ..Default::default()
        };
        let whole = open.read(&tiles, IVec2::ZERO, ALL);
        let area = [IVec2::ZERO, IVec2::new(9, 7)];
        let patch = open.read(&tiles, IVec2::ZERO, area);
        assert_ne!(patch, Open::default().read(&tiles, IVec2::ZERO, area));
        let (rows, remainder) = patch.as_chunks::<10>();
        assert!(remainder.is_empty());
        assert_eq!(rows.len(), 8);
        for (i, row) in rows.iter().enumerate() {
            assert_eq!(row, &whole[i * TILE_CELLS..][..10]);
        }
        assert_eq!(before, tiles);
    }

    #[test]
    fn a_squall_buries_more_than_a_lull_without_reopening_the_track() {
        let mut setup = Setup::default();
        setup.sky.change = 1.;
        setup.sky.snow = 0.5;
        let rate = setup.weather_rate() as f32;
        let (mut lo, mut hi, mut last) = (1_f32, 0_f32, 0_f32);
        for t in 1..=120 {
            let storm = Storm::new(setup, t as f32);
            let added = storm.cover(rate);
            lo = lo.min(added);
            hi = hi.max(added);
            let accumulated = storm.cover(rate * t as f32);
            assert!(accumulated >= last);
            last = accumulated;
        }
        assert!(hi > 2. * lo);
    }

    #[test]
    fn the_tiles_of_a_step_are_shared_out_over_its_frames() {
        let mut powder = Powder {
            settle: true,
            ..Default::default()
        };
        let keys: Vec<_> = (0..12).map(|x| IVec2::new(x, 0)).collect();
        for k in &keys {
            powder.active.insert(*k, (ALL, 100.));
        }
        let mut advance = |now: f32| {
            powder.advance(
                &[],
                now,
                0.,
                Setup::default(),
                [true, false],
                PrintTimes::default(),
            );
            std::mem::take(&mut powder.dirty)
        };
        assert_eq!(advance(10.001).len(), keys.len(), "after a jump");
        // Each step takes 9.6 frames.
        let frames: Vec<_> = (1..=240)
            .map(|i| advance(10.001 + i as f32 / 240.))
            .collect();
        let most = frames.iter().map(Vec::len).max().unwrap();
        assert!(most <= 3, "{most} tiles in one frame");
        for k in &keys {
            let times = frames.iter().flatten().filter(|(d, _)| d == k).count();
            assert!((24..=25).contains(&times), "{k} drawn {times} times");
        }
        // Nothing is left behind when the clock stops.
        assert!(advance(20.).len() == keys.len() && advance(20.).is_empty());
    }
}
