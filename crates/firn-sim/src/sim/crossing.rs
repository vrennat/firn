//! Hear a ski come up out of an existing groove. The shovel has already
//! pressed the snow by the time the boot gets there, so keep a small view
//! of what was there *before* either ski passed. This is a sensor only.
//! Contact forces and the snow ledger don't read it.

use crate::{
    math::{clamp, floor, lerp, sqrt},
    snow::{CELL, SnowTiles},
};
use alloc::vec::Vec;
use glam::DVec3;

// A 4 m square. The incoming row is clear of both tips even in a slide
// or skiing switch. As a foot crosses one cell only the far edge changes.
const WIDTH: i32 = 80;

#[derive(Clone, Debug, Default)]
pub(super) struct Crossing {
    corner: Option<(i32, i32)>,
    depth: Vec<f32>,
    skis: [Boot; 2],
}

fn index(x: i32, z: i32) -> usize {
    (z.rem_euclid(WIDTH) * WIDTH + x.rem_euclid(WIDTH)) as usize
}

// Part of the new interval not covered by the old one.
fn incoming(lo: i32, old: i32) -> core::ops::Range<i32> {
    if lo > old {
        lo.max(old + WIDTH)..lo + WIDTH
    } else {
        lo..old.min(lo + WIDTH)
    }
}

impl Crossing {
    pub fn reset(&mut self) {
        self.corner = None;
        self.skis = [Boot::default(); 2];
    }

    pub fn advance(&mut self, at: DVec3, tiles: &SnowTiles) {
        let cell = |x| (floor(x / CELL) as i32).clamp(-1_000_000_000, 1_000_000_000) - WIDTH / 2;
        let (x, z) = (cell(at.x), cell(at.z));
        if self.corner == Some((x, z)) {
            return;
        }
        let before = self.corner.replace((x, z));
        let (a, b) = before.unwrap_or((x, z + WIDTH));
        if before.is_none() {
            self.depth.resize((WIDTH * WIDTH) as usize, 0.);
            if tiles.is_empty() {
                self.depth.fill(0.);
                return;
            }
        }
        let mut read = |i: i32, j: i32| {
            let centre = |k| (f64::from(k) + 0.5) * CELL;
            let c = tiles.cell(centre(i), centre(j));
            self.depth[index(i, j)] = (-c.height_change()).max(0.);
        };
        for j in incoming(z, b) {
            for i in x..x + WIDTH {
                read(i, j);
            }
        }
        for i in incoming(x, a) {
            for j in z.max(b)..(z + WIDTH).min(b + WIDTH) {
                read(i, j);
            }
        }
    }

    fn under(&self, at: DVec3) -> f64 {
        let Some((a, b)) = self.corner else { return 0. };
        let d = &self.depth;
        let (x, z) = (at.x / CELL - 0.5, at.z / CELL - 0.5);
        let (i, j) = (floor(x) as i32, floor(z) as i32);
        if !(a..a + WIDTH - 1).contains(&i) || !(b..b + WIDTH - 1).contains(&j) {
            return 0.;
        }
        let row = |k| {
            lerp(
                f64::from(d[index(i, k)]),
                f64::from(d[index(i + 1, k)]),
                x - f64::from(i),
            )
        };
        lerp(row(j), row(j + 1), z - f64::from(j))
    }

    pub fn step(&mut self, ski: usize, at: DVec3, load: f64, running: bool) -> Option<f64> {
        let depth = self.under(at);
        self.skis[ski].step(depth, load, running)
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Boot {
    loaded: u8,
    quiet: u8,
    peak: f64,
    lightest: f64,
    exit: u8,
}

impl Boot {
    fn step(&mut self, depth: f64, load: f64, running: bool) -> Option<f64> {
        self.quiet = self.quiet.saturating_sub(1);
        if !running || load < 20. {
            self.peak = 0.;
            self.loaded = 0;
            return None;
        }
        self.loaded = self.loaded.saturating_add(1);
        // Let the landing cue speak first. A scratch on hardpack or an
        // unloaded ski should never sound like climbing out of a rut.
        if self.loaded < 45 || self.quiet > 0 {
            return None;
        }
        if depth > 0.006 {
            self.lightest = if self.peak == 0. {
                load
            } else {
                self.lightest.min(load)
            };
            self.peak = self.peak.max(depth);
            self.exit = 0;
            return None;
        }
        if self.peak == 0. {
            return None;
        }
        // One sharp cue at the reloading lip, even across a pair of tracks.
        // Wait through the few ticks of clear space between the two skis.
        self.exit += 1;
        if self.exit < 9 {
            return None;
        }
        let depth = core::mem::take(&mut self.peak);
        if load < 65. {
            return None;
        }
        let support = clamp(
            (load + 0.55 * (load - self.lightest).max(0.)) / 820.,
            0.,
            1.,
        );
        let relief = clamp((depth - 0.006) / 0.14, 0., 1.);
        self.quiet = 140;
        Some(sqrt(support * relief))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sees_only_the_bed_that_arrived_before_both_skis() {
        let mut sensor = Crossing::default();
        let mut tiles = SnowTiles::default();
        let p = DVec3::new(-1.975, 0., -0.025);
        let q = p + DVec3::new(2.5, 0., -2.5);
        let mark = |tiles: &mut SnowTiles, p: DVec3| {
            tiles.edit(p.x, p.z, |c| c.packed = 0.12);
        };
        sensor.advance(DVec3::ZERO, &tiles);
        mark(&mut tiles, p);
        mark(&mut tiles, q);
        sensor.advance(p, &tiles);
        assert_eq!(sensor.under(p), 0.);
        sensor.advance(q, &tiles);
        assert!((sensor.under(q) - 0.12).abs() < 1e-6);
        // Back across a negative cell boundary. No wrapped value can
        // turn up one square away.
        sensor.advance(p, &tiles);
        assert!((sensor.under(p) - 0.12).abs() < 1e-6);
        sensor.advance(p + DVec3::X * 4., &tiles);
        assert_eq!(sensor.under(p + DVec3::X * 4.), 0.);
        tiles.clear();
        sensor.reset();
        sensor.advance(p, &tiles);
        assert_eq!(sensor.under(p), 0.);
    }

    #[test]
    fn a_pair_of_ruts_gives_one_kick_on_reload_and_none_in_flight() {
        let ride = |load: f64, running: bool, depth: f64| {
            let mut boot = Boot::default();
            let mut hits = Vec::new();
            for i in 0..450 {
                let deep = matches!(i, 80..=98 | 103..=115 | 128..=144 | 305..=337);
                let d = if deep { depth } else { 0. };
                if let Some(hit) = boot.step(d, if deep { 180. } else { load }, running) {
                    hits.push((i, hit));
                }
            }
            hits
        };
        let kicks = ride(720., true, 0.1);
        assert_eq!(kicks.iter().map(|h| h.0).collect::<Vec<_>>(), [124, 346]);
        assert!(kicks[0].1 > ride(280., true, 0.1)[0].1);
        assert!(kicks[0].1 > ride(720., true, 0.03)[0].1);
        assert!(ride(0., true, 0.1).is_empty());
        assert!(ride(720., false, 0.1).is_empty());
        assert!(ride(720., true, 0.001).is_empty());
    }
}
