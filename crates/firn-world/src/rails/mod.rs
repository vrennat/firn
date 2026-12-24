//! Rails, boxes and logs on a place, and the snow in front of them. Their shapes
//! and what a skier feels on them are in [`firn_sim::grind`]. `docs/rails.md`
//! explains how to write one.

pub mod trial;

use crate::World;
use firn_sim::grind::{Lip, Plan, Rail};
use firn_sim::math::{cos, fmax, fmin, sin};
use firn_sim::terrain::{SurfacePoint, Terrain};
use glam::DVec3;
use serde::Deserialize;

/// A rail on a map.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placed {
    /// Where it starts, m.
    pub at: (f64, f64),
    /// Which way it points, degrees: 0 is south, 90 is east.
    #[serde(default)]
    pub turn: f64,
    pub rail: Plan,
}

/// Every piece is longer than the bends at its ends, and there is snow to come
/// from.
pub(crate) fn sound(rail: &Plan) -> bool {
    let long = |l: &firn_sim::grind::Leg| l.long.is_finite() && l.long >= rail.round;
    let sizes = [rail.width, rail.height, rail.round, rail.lip.run];
    !rail.legs.is_empty()
        && rail.legs.iter().all(long)
        && sizes.iter().all(|v| (0.05..20.0).contains(v))
}

/// The rails of a place.
#[derive(Default)]
pub(crate) struct Rails {
    pub all: Vec<Rail>,
    /// West, north, east and south end of all their snow.
    bounds: [f64; 4],
    /// The heaps of snow that reach into each strip of `ROW` metres, with the
    /// west, north, east and south end of each.
    rows: Vec<Vec<([f64; 4], Lip)>>,
}

const ROW: f64 = 4.0;

impl Rails {
    pub fn build(world: &World) -> Self {
        let mut placed: Vec<_> = world.mountain().rails.iter().collect();
        for track in world.park().iter().flat_map(|p| p.tracks()) {
            placed.extend(track.rails());
        }
        let ground = |x: f64, z: f64| world.surface(x, z).height;
        let all: Vec<_> = (placed.iter())
            .map(|p| {
                let turn = p.turn.to_radians();
                let along = DVec3::new(sin(turn), 0.0, cos(turn));
                Rail::build(&p.rail, &ground, p.at.0, p.at.1, along)
            })
            .collect();
        let mut rails = Self {
            all,
            ..Self::default()
        };
        rails.sort();
        rails
    }

    fn sort(&mut self) {
        let heaps: Vec<_> = (self.all.iter())
            .map(|r| (r.lip().bounds(), *r.lip()))
            .collect();
        let Some((first, _)) = heaps.first() else {
            return;
        };
        self.bounds = heaps.iter().fold(*first, |b, (h, _)| {
            [
                fmin(b[0], h[0]),
                fmin(b[1], h[1]),
                fmax(b[2], h[2]),
                fmax(b[3], h[3]),
            ]
        });
        let [_, north, _, south] = self.bounds;
        self.rows = (0..=((south - north) / ROW) as usize)
            .map(|i| {
                let from = north + i as f64 * ROW;
                let within = |(b, _): &&([f64; 4], Lip)| b[1] <= from + ROW && b[3] >= from;
                heaps.iter().filter(within).copied().collect()
            })
            .collect();
    }

    /// Adds the snow in front of a rail to the ground.
    #[inline]
    pub fn heap(&self, x: f64, z: f64, point: &mut SurfacePoint) {
        let [west, north, east, south] = self.bounds;
        if self.rows.is_empty() || x < west || x > east || z < north || z > south {
            return;
        }
        for (b, lip) in &self.rows[((z - north) / ROW) as usize] {
            if x > b[0] && x < b[2] && z > b[1] && z < b[3] {
                let snow = lip.snow(x, z);
                point.height += snow.height;
                point.dhdx += snow.dhdx;
                point.dhdz += snow.dhdz;
            }
        }
    }
}
