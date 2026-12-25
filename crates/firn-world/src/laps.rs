//! Lines that are skied over and over, down a pipe and back to the top at once.
use firn_sim::math::{clamp, sqrt};
use firn_sim::sim::Spawn;

use crate::World;
use crate::mountain::Descent;

/// Where a skier is on such a line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lap {
    /// Which of the drop points it starts from.
    pub drop: usize,
    /// They are on the way out, which is the last stretch of the line.
    pub over: bool,
}

/// Speed at the start of another lap, m/s: that of a first small push.
const PUSH: f64 = 2.0;

impl World {
    /// The line that a point is on or nearest to, if this is a place of laps. Of
    /// two that share a part, the first in the file.
    pub fn lap(&self, x: f64, z: f64) -> Option<Lap> {
        let mountain = self.mountain();
        if !mountain.laps {
            return None;
        }
        let mut best = (f64::INFINITY, None);
        for (drop, d) in mountain.drops.iter().enumerate() {
            let (far, over) = beside(d, (x, z));
            if far < best.0 - 1.0e-9 {
                best = (far, Some(Lap { drop, over }));
            }
        }
        best.1
    }

    /// Back to the top of the line that a skier is on. On the way out, where they
    /// spread over one wide slope, and where two lines share a part, that is the one
    /// they came down: the nearest start to where they began.
    pub(crate) fn next_lap(&self, x: f64, z: f64, from: (f64, f64)) -> Option<Spawn> {
        let near = self.lap(x, z)?;
        let drops = &self.mountain().drops;
        let far = |i: &usize| off(drops[*i].at, drops[*i].at, from);
        let came = (0..drops.len()).min_by(|a, b| far(a).total_cmp(&far(b)))?;
        let away = |i: usize| beside(&drops[i], (x, z)).0;
        let same = near.over || away(came) < away(near.drop) + 1.0;
        let start = &self.drop_points()[if same { came } else { near.drop }];
        Some(Spawn {
            x: start.position.x,
            z: start.position.z,
            heading: start.facing.with_y(0.0),
            speed: PUSH,
        })
    }
}

/// Metres from a point to a line, and whether its last stretch is the nearest.
fn beside(drop: &Descent, p: (f64, f64)) -> (f64, bool) {
    let mut best = (f64::INFINITY, false);
    let mut from = drop.at;
    for (i, &to) in drop.line.iter().enumerate() {
        let far = off(from, to, p);
        if far < best.0 - 1.0e-9 {
            best = (far, i > 0 && i + 1 == drop.line.len());
        }
        from = to;
    }
    best
}

/// Metres from a point to the stretch between two others.
fn off(a: (f64, f64), b: (f64, f64), p: (f64, f64)) -> f64 {
    let (dx, dz) = (b.0 - a.0, b.1 - a.1);
    let long = dx * dx + dz * dz;
    let t = clamp(
        ((p.0 - a.0) * dx + (p.1 - a.1) * dz) / long.max(1.0e-9),
        0.0,
        1.0,
    );
    let (x, z) = (a.0 + dx * t - p.0, a.1 + dz * t - p.1);
    sqrt(x * x + z * z)
}
